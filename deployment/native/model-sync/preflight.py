"""Exercise the installed Core binary on a disposable, loopback-only PostgreSQL cluster."""

from copy import deepcopy
import http.cookiejar
import json
import os
import pathlib
import pwd
import secrets
import shutil
import socket
import subprocess
import tempfile
import time
import tomllib
import urllib.error
import urllib.request

from catalog import require
from release import db_value, validate


def bootstrap_catalog(doc):
    """Keep paused targets in the DB while satisfying static startup validation."""
    routing = deepcopy(doc["routing"])
    prices = deepcopy(doc["pricing"])
    paused = {u["id"] for u in routing["upstreams"] if not u["enabled"]}
    for route in routing["routes"]:
        if not route["enabled"]:
            continue
        for target in route["targets"]:
            if target["upstream_id"] in paused and target["weight"] > 0:
                target["enabled"] = False
        if not any(t["enabled"] and t["weight"] > 0 for t in route["targets"]):
            route["enabled"] = False
    if routing != doc["routing"]:
        # The actual snapshot must supersede this disposable startup document.
        require(routing["version"] > 1 and prices["version"] > 1, "paused_initial_release")
        routing["version"] -= 1
        prices["version"] -= 1
    return routing, prices


def preflight(core, model_file, before, request, items):
    home = pathlib.Path(__file__).resolve().parent
    pg = pathlib.Path("/usr/bin")
    configured = tomllib.loads(pathlib.Path(model_file).read_text())
    with tempfile.TemporaryDirectory(prefix="lmm-catalog-", dir="/var/tmp") as tmp:
        working = pathlib.Path(tmp)
        for name in ("grants.sql", "verify-channel-observations-owner.sql"):
            shutil.copyfile(home / name, working / name)

        def port():
            with socket.socket() as s:
                s.bind(("127.0.0.1", 0))
                return s.getsockname()[1]

        pgport, port_http = port(), port()
        require(pgport != port_http, "port_busy")
        pgdir = working / "pg"
        runtime = working / "runtime"
        pgdir.mkdir(mode=0o700)
        runtime.mkdir(mode=0o700)
        pguser = pwd.getpwnam("postgres")
        app = pwd.getpwnam("lmm-core")
        os.chown(pgdir, pguser.pw_uid, pguser.pw_gid)
        os.chown(runtime, app.pw_uid, app.pw_gid)
        os.chmod(working, 0o711)
        os.umask(0o077)
        database = "catalog_isolated"

        def call(args, input=None, timeout=60, env=None):
            p = subprocess.run(
                [str(x) for x in args],
                input=input,
                text=True,
                capture_output=True,
                timeout=timeout,
                env=env,
            )
            if p.returncode:
                raise RuntimeError("preflight command failed: " + str(args[0]))
            return p.stdout

        def aspg(*args):
            return ["runuser", "-u", "postgres", "--", *args]

        def ascore(*args):
            return ["runuser", "-u", "lmm-core", "--", *args]

        def sql(query, db=database):
            return call(
                aspg(
                    pg / "psql",
                    "-XqAtw",
                    "-h",
                    pgdir,
                    "-p",
                    str(pgport),
                    "-v",
                    "ON_ERROR_STOP=1",
                    "-U",
                    "postgres",
                    "-d",
                    db,
                ),
                query,
            ).strip()

        def file(p, v):
            p.write_bytes(v if isinstance(v, bytes) else v.encode())
            if p.parent == runtime:
                os.chown(p, app.pw_uid, app.pw_gid)
            return str(p)

        def config(path, value):
            return json.dumps(str(path / value))

        started = False
        proc = None
        try:
            call(
                aspg(
                    pg / "initdb",
                    "-D",
                    pgdir / "db",
                    "-U",
                    "postgres",
                    "--auth-local=peer",
                    "--auth-host=scram-sha-256",
                    "--encoding=UTF8",
                    "--locale=C",
                    "--wal-segsize=1",
                    "--no-sync",
                ),
                timeout=50,
            )
            call(
                aspg(
                    pg / "pg_ctl",
                    "-D",
                    pgdir / "db",
                    "-l",
                    pgdir / "pg.log",
                    "-o",
                    f"-k {pgdir} -p {pgport} -c listen_addresses=127.0.0.1 -c shared_buffers=8MB -c max_connections=24 -c min_wal_size=2MB -c max_wal_size=8MB",
                    "-w",
                    "start",
                )
            )
            started = True
            installer_pw, runtime_pw = secrets.token_hex(20), secrets.token_hex(20)
            sql(
                f"""CREATE ROLE lmm_core_owner NOLOGIN;
            CREATE ROLE fixture_installer LOGIN NOINHERIT PASSWORD '{installer_pw}';
            CREATE ROLE fixture_runtime LOGIN NOINHERIT PASSWORD '{runtime_pw}';
            GRANT lmm_core_owner TO fixture_installer WITH INHERIT FALSE, SET TRUE;
            CREATE DATABASE {database} OWNER lmm_core_owner;""",
                db="postgres",
            )
            sql(
                f"REVOKE ALL ON DATABASE {database} FROM PUBLIC; GRANT CONNECT ON DATABASE {database} TO fixture_installer,fixture_runtime; REVOKE CREATE ON SCHEMA public FROM PUBLIC;"
            )
            url = (
                lambda user, pw: f"postgresql://{user}:{pw}@127.0.0.1:{pgport}/{database}?sslmode=disable"
            )
            owner = file(
                runtime / "owner.toml",
                f'version=1\n[database]\nurl_file={json.dumps(file(runtime/"owner.url",url("fixture_installer",installer_pw)+"&options=-c%20role%3Dlmm_core_owner"))}\n',
            )
            call(ascore(core, "--config", owner, "init-db"), timeout=100)
            password = "V!a0" + secrets.token_hex(7)
            result = json.loads(
                call(
                    ascore(core, "--config", owner, "create-first-owner"),
                    json.dumps(
                        {
                            "username": "catalogtest",
                            "display_name": "Isolated catalog validation",
                            "password": password,
                        }
                    ),
                )
            )
            require(result["setup_completed"] is True, "setup_failed")
            env = {
                **os.environ,
                "PGHOST": "127.0.0.1",
                "PGPORT": str(pgport),
                "PGUSER": "fixture_installer",
                "PGPASSWORD": installer_pw,
                "PGDATABASE": database,
                "PGOPTIONS": "-c role=lmm_core_owner",
            }
            psql = [
                pg / "psql",
                "-Xqw",
                "-v",
                "ON_ERROR_STOP=1",
                "-v",
                "runtime_role=fixture_runtime",
                "-v",
                "enable_console=true",
                "-v",
                "enable_events=true",
                "-v",
                "enable_web_identity=true",
                "-v",
                "enable_models=true",
                "-v",
                "enable_images=true",
                "-v",
                "enable_tool_market=true",
                "-f",
                working / "grants.sql",
            ]
            call(psql, env=env)
            (runtime / "owner.url").unlink()
            (runtime / "owner.toml").unlink()
            groups = sorted({i["policy"]["group"] for i in items})
            sql(
                "INSERT INTO core_identity.user_routing_groups(user_id,group_name,enabled,source_reference) SELECT 1, g,true,'catalog-validation' FROM jsonb_array_elements_text("
                + db_value(groups)
                + ") AS t(g);"
            )
            image_token, tool_token, identity_token = [secrets.token_hex(32) for _ in range(3)]
            addr = f"127.0.0.1:{port_http}"
            origin = "http://" + addr
            file(runtime / "runtime.url", url("fixture_runtime", runtime_pw))
            file(runtime / "refresh", secrets.token_bytes(32))
            file(runtime / "image.token", image_token)
            file(runtime / "tool.token", tool_token)
            file(runtime / "identity.token", identity_token)
            loop = f"""version=1
        [server]
        listen={json.dumps(addr)}
        worker_threads=1
        max_inflight=4
        [database]
        url_file={config(runtime,'runtime.url')}
        max_connections=4
        [console]
        enabled=true
        [identity.web]
        origin={json.dumps(origin)}
        refresh_key_file={config(runtime,'refresh')}
        local_http=true
        user_agreement_enabled=false
        privacy_policy_enabled=false
        [rpc]
        socket={config(runtime,'identity.sock')}
        token_file={config(runtime,'identity.token')}
        [model]
        config_file={json.dumps(model_file)}
        local_http=false
        [tool_market]
        socket={config(runtime,'tool.sock')}
        token_file={config(runtime,'tool.token')}
        [images]
        socket={config(runtime,'tool.sock')}
        token_file={config(runtime,'image.token')}
        """

            def inline(value):
                if isinstance(value, str):
                    return json.dumps(value, ensure_ascii=False)
                if isinstance(value, bool):
                    return str(value).lower()
                if isinstance(value, int):
                    return str(value)
                if isinstance(value, list):
                    return "[" + ", ".join(map(inline, value)) + "]"
                if isinstance(value, dict):
                    return (
                        "{ "
                        + ", ".join(
                            inline(k) + " = " + inline(v) for k, v in value.items() if v is not None
                        )
                        + " }"
                    )
                raise TypeError(type(value))

            doc, bindings = before
            # Seed an independent installation with the same routes and prices. Use a
            # generated provider secret for every credential reference in this fixture.
            configured["routing"], configured["prices"] = bootstrap_catalog(doc)
            configured["external_models"] = bindings["contexts"]
            refs = {
                (u["credential"]["id"], u["credential"]["revision"]): u["credential"]
                for u in doc["routing"]["upstreams"]
                if u["enabled"]
            }
            provider_key = file(runtime / "synthetic-provider", secrets.token_hex(32))
            configured["credentials"] = [
                {"reference": ref, "secret_file": provider_key} for ref in refs.values()
            ]
            for provider in configured["image_providers"]:
                provider["secret_file"] = provider_key
            if "channel_secret_key_file" in configured:
                configured["channel_secret_key_file"] = file(
                    runtime / "channel-key", secrets.token_bytes(32)
                )
            model = file(
                runtime / "model.toml",
                "".join(inline(k) + " = " + inline(v) + "\n" for k, v in configured.items()),
            )
            loop = loop.replace(json.dumps(model_file), json.dumps(model))
            sql(
                "SELECT public.routing_control_publish("
                + ",".join(map(db_value, (doc["routing"], doc["pricing"], bindings)))
                + ",NULL,NULL);"
            )
            # Keep the isolated installation's discovery loop idle, even if the
            # first test owner has the same numeric ID as a production operator.
            sql("""INSERT INTO core_channels.catalog_observations
                (channel_id,credential_id,credential_revision,binding_sha256,result,started_at,duration_ms)
                SELECT id,1,1,sha256('fixture'::bytea),'failed',transaction_timestamp(),0
                FROM core_channels.identities ON CONFLICT DO NOTHING;""")
            live = file(runtime / "core.toml", loop)
            call(ascore(core, "--config", live, "check-db"), timeout=50)
            with open(working / "core.log", "w") as log:
                proc = subprocess.Popen(
                    ascore(core, "--config", live, "serve"),
                    stdout=log,
                    stderr=subprocess.STDOUT,
                    start_new_session=True,
                )
            for _ in range(35):
                if proc.poll() is not None:
                    raise RuntimeError("isolated core exited")
                try:
                    urllib.request.urlopen(origin + "/health/model-ready", timeout=1).close()
                    break
                except Exception:
                    time.sleep(1)
            else:
                raise RuntimeError("isolated core readiness timeout")
            jar = http.cookiejar.CookieJar()
            opener = urllib.request.build_opener(
                urllib.request.ProxyHandler({}), urllib.request.HTTPCookieProcessor(jar)
            )

            def web(path, body=None, credential=None, method=None):
                headers = {
                    "Origin": origin,
                    "Content-Type": "application/json",
                    "Accept": "application/json",
                }
                if credential is not None:
                    headers["Authorization"] = "Bearer " + credential
                request = urllib.request.Request(
                    origin + path,
                    data=None if body is None else json.dumps(body).encode(),
                    headers=headers,
                    method=method,
                )
                try:
                    with opener.open(request, timeout=30) as response:
                        return json.load(response)
                except urllib.error.HTTPError as e:
                    raise RuntimeError(f"preflight {path}: HTTP {e.code}") from None

            login = web("/api/user/login", {"username": "catalogtest", "password": password})
            session = login["data"]["access_token"]

            def admin(path, body=None, method=None):
                return web(path, body, credential=session, method=method)

            return validate(admin, sql, before, request, items)

        finally:
            if proc is not None and proc.poll() is None:
                import signal

                os.killpg(proc.pid, signal.SIGTERM)
                try:
                    proc.wait(timeout=16)
                except subprocess.TimeoutExpired:
                    os.killpg(proc.pid, signal.SIGKILL)
                    proc.wait()
            if started:
                call(aspg(pg / "pg_ctl", "-D", pgdir / "db", "-m", "fast", "-w", "stop"), timeout=35)
