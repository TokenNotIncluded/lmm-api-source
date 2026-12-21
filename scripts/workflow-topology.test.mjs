import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

const root = new URL('../', import.meta.url);
const read = (path) => readFileSync(new URL(path, root), 'utf8');
const workflow = (name) => read(`.github/workflows/${name}.yml`);

// These fixtures create and mutate their own repositories, including submodules.
const gitFixtureEnvironment = Object.fromEntries(
  Object.entries(process.env).filter(([key]) => !key.startsWith('GIT_'))
);

// Source contracts complement actionlint and runtime tests. They do not assert
// that unimplemented business modules are ready or that release is authorized.
test('preview workflows stay read-only and source publication never grants server access', () => {
  const files = readdirSync(new URL('.github/workflows/', root))
    .filter((name) => /\.ya?ml$/.test(name));
  for (const name of ['core-protocol.yml', 'microservice-distribution.yml']) {
    assert.ok(files.includes(name), `missing workflow: ${name}`);
  }
  for (const name of ['ci.yml', 'deploy.yml', 'server-ops.yml', 'web-deploy.yml']) {
    assert.ok(!files.includes(name));
  }
  assert.ok(files.every((name) => !name.endsWith('-review.yml')));
  for (const file of files) {
    const source = read(`.github/workflows/${file}`);
    assert.doesNotMatch(source, /PRODUCTION_SSH|production-auto-deploy|deploy-production|server-ops|inputs\.deploy/);
    assert.doesNotMatch(source, /environment:\s*production/);
    assert.doesNotMatch(source, /^\s*(?:run:\s*)?(?:ssh|scp|rsync)\s/m);
    assert.doesNotMatch(source, /id-token: write/);
    if (file !== 'source-release.yml') {
      assert.doesNotMatch(source, /contents: write|gh release\s/);
    }
  }
  for (const path of ['.github/actions/deploy-production/action.yml', '.github/server-ops-343-request.json',
    '.github/s11-rebase.py', '.github/s11-rebase-plan.json',
    'scripts/auto-deploy-production-release.sh', 'scripts/server-ops.py']) {
    assert.throws(() => read(path), /ENOENT/);
  }
  assert.throws(() => workflow('release-go'), /ENOENT/);
  assert.throws(() => workflow('release-web'), /ENOENT/);
  assert.throws(() => workflow('deploy-web-frontend'), /ENOENT/);
  assert.throws(() => workflow('server-release-qualification'), /ENOENT/);
  assert.throws(() => read('scripts/ci/qualify-go-migration-startup.sh'), /ENOENT/);
});

test('OpenCode fixture runs the pinned child and real host without privileged events', () => {
  const source = workflow('opencode-lmm-auth');
  assert.match(source, /permissions:\n  contents: read/);
  assert.doesNotMatch(source, /pull_request_target|secrets\.|contents: write/);
  assert.match(source, /persist-credentials: false/);
  assert.match(source, /git submodule update --init --depth 1 -- packages\/opencode-lmm-auth/);
  assert.match(source, /^    runs-on: ubuntu-24\.04$/m);
  assert.match(source, /      v2_only:\n(?:        description:[^\n]*\n)?        type: boolean\n        default: false/);
  const matrix = source.match(/^        host-version: \$\{\{ fromJSON\(inputs\.v2_only && '([^']+)' \|\| '([^']+)'\) \}\}$/m);
  assert.ok(matrix, 'expected v2_only to select the host matrix');
  assert.deepEqual(JSON.parse(matrix[1]), ['2.1.4']);
  assert.deepEqual(JSON.parse(matrix[2]), ['1.18.34', '1.19.4', '2.1.4']);

  const steps = source.split('\n      - ');
  const stepFor = (line) => {
    const matching = steps.filter((step) => step.split('\n').some((value) => value.trim() === line));
    assert.equal(matching.length, 1, line);
    return matching[0];
  };
  const legacyInstall = stepFor('node "$(npm root --global)/opencode-ai/postinstall.mjs"');
  assert.match(legacyInstall, /^        if: matrix\.host-version != '2\.1\.4'$/m);
  assert.match(legacyInstall, /^          HOST_VERSION: \$\{\{ matrix\.host-version \}\}$/m);
  assert.match(legacyInstall, /^          npm install --global --ignore-scripts --no-package-lock --no-audit --no-fund "opencode-ai@\$HOST_VERSION"$/m);

  const legacyVerify = stepFor('run: npm run test:host && npm run test:integration');
  assert.match(legacyVerify, /^        if: matrix\.host-version != '2\.1\.4'$/m);
  assert.match(legacyVerify, /^        working-directory: packages\/opencode-lmm-auth$/m);

  const native = stepFor('npm run test:v2');
  assert.match(native, /^        if: matrix\.host-version == '2\.1\.4'$/m);
  assert.match(native, /^        working-directory: packages\/opencode-lmm-auth$/m);
  assert.match(native, /^          host="\$RUNNER_TEMP\/opencode-v2-host"$/m);
  assert.match(native, /^          npm install --prefix "\$host" --ignore-scripts --no-package-lock --no-audit --no-fund @opencode\/cli@2\.1\.4$/m);
  assert.match(native, /^          node "\$host\/node_modules\/@opencode\/cli\/postinstall\.mjs"$/m);
  assert.match(native, /^          export OPENCODE_V2_BIN="\$host\/node_modules\/@opencode\/cli\/bin\/opencode\.exe"$/m);
});

test('source publication requires the exact qualified main revision and immutable registry lock', () => {
  const source = workflow('source-release');
  const [qualify, publish] = source.split('  publish:\n');
  assert.match(qualify, /permissions:\n  contents: read/);
  assert.match(qualify, /scripts\/source-release\.py --github-output/);
  assert.match(qualify, /scripts\/test-source-release\.py/);
  assert.match(qualify, /cargo \+1\.100\.0 clippy .* --locked --lib -- -D warnings/);
  assert.match(qualify, /cargo \+1\.100\.0 test .* --locked --lib relay::/);
  assert.doesNotMatch(qualify, /GH_TOKEN|contents: write|continue-on-error|services:\n/);
  assert.match(publish, /needs: qualify/);
  assert.match(publish, /permissions:\n      contents: write/);
  assert.match(publish, /ref: \$\{\{ needs\.qualify\.outputs\.revision \}\}/);
  assert.match(publish, /sha256sum --check SHA256SUMS/);
  assert.match(publish, /api\("git\/ref\/heads\/main"\)\["object"\]\["sha"\] != revision/);
  assert.match(publish, /existing release tag identifies a different commit/);
  assert.match(publish, /"--verify-tag"/);
  assert.match(publish, /"--prerelease"/);
  assert.match(qualify, /name: Preserve qualification diagnostics\n        if: always\(\)\n        uses: actions\/upload-artifact@/);
  assert.doesNotMatch(publish, /always\(\)|failure\(\)/);
  assert.doesNotMatch(source, /continue-on-error|cargo publish|docker push|systemctl|DATABASE_URL|secrets\./);
  assert.equal(source.match(/github\.ref == 'refs\/heads\/main'/g)?.length, 2);
  const guard = read('scripts/source-release.py');
  assert.match(guard, /REGISTRY = "registry\+https:\/\/github.com\/rust-lang\/crates.io-index"/);
  assert.match(guard, /lockfile must resolve the exact registry zconv archive/);
});

test('workflows initialize only their required pinned submodules', () => {
  const dependencies = {
    lmm: ['apps/cli'],
    'microservice-distribution': ['apps/cli', 'apps/cli'],
    'linux-packages': ['apps/cli'],
    'core-protocol': ['apps/cli'],
  };
  for (const [name, paths] of Object.entries(dependencies)) {
    const source = workflow(name);
    const commands = [...source.matchAll(/git submodule update[^\n]*/g)].map((match) => match[0]);
    assert.deepEqual(commands, paths.map((path) => 'git submodule update --init --depth 1 -- ' + path), name);
    assert.doesNotMatch(source, /submodules:\s*(?:true|recursive)/);
  }
  assert.match(workflow('lmm'), /name: Initialize the pinned CLI only\n        working-directory: \.\n/);
});

test('retired single-server deployment tools cannot bypass the preview boundary', () => {
  for (const path of ['scripts/web-ship.py', 'scripts/fetch-deploy-artifact.sh',
    'scripts/build-release-package.sh', 'scripts/reconcile-frontend-package.py',
    'scripts/server-repairs/install-cluster-nginx.sh', 'scripts/render-frontend-proxy-overlay.py',
    'scripts/lmm-api-deploy.sh', '.github/required-release-checks.txt',
    '.github/required-go-web-release-checks.txt']) {
    assert.throws(() => read(path), /ENOENT/, path);
  }
  const preview = workflow('microservice-distribution');
  assert.ok(preview.includes(`components='["core","extensions","cli","web"]'`));
  assert.ok(preview.includes('component: ${{ fromJSON(needs.contracts.outputs.components) }}'));
  assert.match(preview, /scripts\/build-distribution\.py verify/);
  assert.match(preview, /Preserve preview archives only/);
  assert.doesNotMatch(preview, /LMM_WEB_DEPLOY|PRODUCTION_SSH|gh release|pacman|systemctl/);
});

test('Workflows use bounded manual and publication triggers', () => {
  for (const file of readdirSync(new URL('.github/workflows/', root)).filter((name) => /\.ya?ml$/.test(name))) {
    const source = read(`.github/workflows/${file}`);
    const block = source.match(/^on:\n((?:[ \t].*\n|\n)*)/m);
    assert.ok(block, `${file}: event block is required`);
    const events = [...block[1].matchAll(/^  ([\w-]+):/gm)].map((match) => match[1]);
    if (file === 'core-protocol.yml') {
      assert.deepEqual([...events].sort(), ['schedule', 'workflow_call', 'workflow_dispatch']);
      assert.match(block[1], /^    - cron: ['"]7,37 \* \* \* \*['"]$/m);
      assert.ok(source.includes("group: core-protocol-${{ inputs.browser_only && 'browser' || 'full' }}-${{ github.sha }}"));
      assert.match(source, /only_if_unverified:[\s\S]*?type: boolean\n        default: false/);
      assert.ok(source.includes("inputs.only_if_unverified && !inputs.browser_only"));
      assert.equal(source.split("if: ${{ env.CHECK_HISTORY == 'true' }}").length - 1, 2);
      assert.match(source, /cancel-in-progress: false/);
      assert.match(source, /permissions:\n  contents: read/);
      assert.doesNotMatch(source, /secrets\.|contents: write|pull_request_target|environment: production/);
    } else if (file === 'main-checks.yml') {
      assert.deepEqual(events, ['push']);
      assert.match(block[1], /push:\n    branches: \[main\]/);
      assert.match(source, /git diff --check/);
      assert.ok(source.includes('node --test scripts/workflow-topology.test.mjs'));
      assert.ok(source.includes('test_core_cadence.py'));
    } else if (file === 'live-protocol-matrix.yml') {
      assert.deepEqual(events, ['push', 'pull_request', 'workflow_dispatch']);
      assert.ok(block[1].includes("push:\n    branches: [main]\n    paths: ['tests/live_protocol_matrix/**', 'tests/mocklab/**', '.github/workflows/live-protocol-matrix.yml']"));
      assert.ok(block[1].includes("pull_request:\n    paths: ['tests/live_protocol_matrix/**', 'tests/mocklab/**', '.github/workflows/live-protocol-matrix.yml']"));
      assert.match(source, /permissions:\n  contents: read/);
      assert.doesNotMatch(source, /pull_request_target|contents: write|id-token: write|environment: production|gh release/);
      const [offline, live] = source.split('  live:\n');
      assert.ok(live, 'live job must be separate from offline fixture jobs');
      assert.doesNotMatch(offline, /secrets\./);
      assert.ok(offline.includes("if: github.event_name == 'workflow_dispatch' && inputs.windows_core"));
      assert.ok(offline.includes("if: github.event_name == 'workflow_dispatch' && inputs.mock_core"));
      assert.ok(offline.includes("python -B tests/live_protocol_matrix/mock_matrix.py --output mock-matrix.json"));
      assert.ok(offline.includes("DATABASE_URL: postgres://postgres:postgres@127.0.0.1:5432/postgres"));
      assert.ok(offline.includes("--test native_model_http --test model_process"));
      assert.ok(offline.includes('LMM_MODEL_PROCESS_CORE_SHA256'));
      assert.ok(live.includes("if: github.event_name == 'workflow_dispatch' && inputs.run_live && github.ref == 'refs/heads/main'"));
      assert.ok(live.includes('needs: runner-tests'));
      assert.deepEqual([...live.matchAll(/secrets\.([A-Z0-9_]+)/g)].map((match) => match[1]), ['LMM_MATRIX_API_KEY']);
      assert.ok(live.includes('LMM_MATRIX_ORIGIN: https://api.lmm.best'));
      assert.match(source, /run_live:[\s\S]*?type: boolean\n        default: false/);
    } else if (file === 'source-release.yml') {
      assert.deepEqual(events, ['workflow_dispatch', 'push']);
      assert.match(block[1], /push:\n    branches: \[main\]\n    paths: \[\.github\/source-release-request\.json\]/);
      assert.doesNotMatch(source, /pull_request_target|id-token: write|environment: production/);
    } else if (file === 'linux-packages.yml') {
      assert.deepEqual(events, ['workflow_dispatch', 'workflow_call']);
      assert.match(source, /permissions:\n  contents: read/);
      assert.doesNotMatch(source, /secrets\.|contents: write|id-token: write|pull_request_target|gh release|environment: production/);
      assert.match(source, /packaging\/linux\/test_native\.py/);
    } else if (file === 'microservice-distribution.yml') {
      assert.deepEqual(events, ['workflow_dispatch', 'workflow_call']);
      assert.match(source, /permissions:\n  contents: read/);
      assert.doesNotMatch(source, /secrets\.|contents: write|id-token: write|pull_request_target|gh release|environment: production/);
      assert.match(source, /scripts\/build-distribution\.py verify/);
      assert.match(source, /scripts\/test-legal-process\.py/);
    } else {
      assert.deepEqual(events, ['workflow_dispatch'], `${file}: no new automatic publication or deployment`);
    }
    assert.doesNotMatch(source, /wip\/|github\.repository == 'TokenNotIncluded\/lmm-api'/);
  }
});

test('main quick checks select Web suites and service boundaries by changed paths', (t) => {
  const source = workflow('main-checks');
  const step = source.split('      - name: Check the pushed changes\n')[1].split('\n      - ')[0];
  const script = step.split('        run: |\n')[1].replace(/^          /gm, '');
  const directory = mkdtempSync(join(tmpdir(), 'lmm-main-web-scope-'));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  const env = {
    ...gitFixtureEnvironment, GIT_CONFIG_GLOBAL: '/dev/null', GIT_CONFIG_NOSYSTEM: '1',
    GIT_AUTHOR_NAME: 'Web scope fixture', GIT_AUTHOR_EMAIL: 'fixture@example.test',
    GIT_COMMITTER_NAME: 'Web scope fixture', GIT_COMMITTER_EMAIL: 'fixture@example.test',
  };
  const git = (...args) => execFileSync('git', args, {
    cwd: directory, env, encoding: 'utf8', stdio: 'pipe',
  }).trim();
  git('init', '-q', '-b', 'main');
  git('commit', '--allow-empty', '-qm', 'base');
  for (const [path, types, errors] of [
    ['apps/web/src/features/native-users/page.test.tsx', true, false],
    ['apps/web/src/features/auth/page.tsx', true, false],
    ['apps/web/tsconfig.app.json', true, false],
    ['apps/web/src/lib/http-client.ts', true, true],
    ['bun.lock', true, true],
    ['services/core/src/main.rs', false, false],
    ['services/extensions/internal/modules/payments/subscription_creem.go', false, false],
    ['scripts/test-core-boundaries.py', false, false],
  ]) {
    const before = git('rev-parse', 'HEAD');
    const file = join(directory, path);
    mkdirSync(join(file, '..'), { recursive: true });
    writeFileSync(file, 'fixture\n');
    git('add', '--', path);
    git('commit', '-qm', path);
    const output = join(directory, 'outputs');
    rmSync(output, { force: true });
    execFileSync('bash', ['-euo', 'pipefail', '-c', script], {
      cwd: directory, env: { ...env, BEFORE: before, GITHUB_SHA: git('rev-parse', 'HEAD'), GITHUB_OUTPUT: output },
      stdio: 'pipe',
    });
    const flags = readFileSync(output, 'utf8').trim().split('\n');
    assert.equal(flags.includes('web_types=true'), types, path);
    assert.equal(flags.includes('web_errors=true'), errors, path);
    assert.equal(flags.includes('service_boundaries=true'), path.startsWith('services/') || path === 'scripts/test-core-boundaries.py', path);
  }
  const job = source.split('  web-errors:\n')[1];
  assert.ok(job.includes("if: ${{ needs.quick.outputs.web_types == 'true' || needs.quick.outputs.web_errors == 'true' }}"));
  assert.equal(job.match(/if: \$\{\{ needs\.quick\.outputs\.web_errors == 'true' \}\}/g)?.length, 3);
  assert.match(job, /name: Check Web types\n        run: bun run typecheck:web/);
});

test('distribution builds use the checked source and shipped TOML resources', () => {
  const source = workflow('microservice-distribution');
  const [contracts, build] = source.split('  build:\n');
  assert.match(contracts, /source_revision: \$\{\{ steps\.source\.outputs\.revision \}\}/);
  assert.match(contracts, /revision=\$\(git rev-parse HEAD\)/);
  assert.match(contracts, /echo "revision=\$revision" >> "\$GITHUB_OUTPUT"/);
  assert.match(contracts, /git merge-base --is-ancestor "\$revision" "\$GITHUB_SHA"/);
  assert.match(build, /ref: \$\{\{ needs\.contracts\.outputs\.source_revision \}\}/);
  assert.doesNotMatch(build, /ref: \$\{\{ inputs\.source_ref/);
  const dockerfile = read('deployment/docker/extensions.Dockerfile');
  const [, example] = dockerfile.match(/^COPY config\/legal\/(site\.example\.toml) /m);
  assert.ok(build.includes(`test -s /usr/share/lmm/legal/${example}`));
  for (const privateOrRetired of ['site.toml', 'site.json', 'site.example.json']) {
    assert.ok(build.includes(`test ! -e /usr/share/lmm/legal/${privateOrRetired}`));
  }
});

test('preview component selection preserves default scope and rejects unsupported requests before building', () => {
  const source = workflow('microservice-distribution');
  const [dispatch, called] = source.split('  workflow_call:');
  assert.match(dispatch, /      component:\n        description:[^\n]*\n        default: all\n        type: choice\n        options: \[all, backend, web, extensions\]/);
  assert.match(called, /      component:\n        description:[^\n]*\n        required: false\n        default: all\n        type: string/);
  const [contracts, build] = source.split('  build:\n');
  assert.ok(contracts.includes("SELECTED_COMPONENT: ${{ inputs.component || 'all' }}"));
  assert.match(build, /needs: contracts/);
  assert.match(build, /component: \$\{\{ fromJSON\(needs\.contracts\.outputs\.components\) \}\}/);
  assert.doesNotMatch(build, /inputs\.component|SELECTED_COMPONENT|continue-on-error/);
  const step = contracts.split('      - name: Freeze the source used by all build jobs\n')[1].split('\n      - ')[0];
  const script = step.split('        run: |\n')[1].replace(/^          /gm, '');
  const directory = mkdtempSync(join(tmpdir(), 'lmm-distribution-component-'));
  const output = join(directory, 'output');
  const scope = join(directory, 'scope');
  const revision = 'a'.repeat(40);
  const prelude = `
    git() {
      case "$*" in
        'rev-parse HEAD') printf '%s\\n' "$FIXTURE_REVISION" ;;
        "merge-base --is-ancestor $FIXTURE_REVISION $GITHUB_SHA") return "$ANCESTOR_STATUS" ;;
        *) return 99 ;;
      esac
    }
    python3() {
      printf '%s\\n' "$*" >> "$SCOPE_PROBE"
      return "$SCOPE_STATUS"
    }
  `;
  const execute = (component, scopeStatus = 1, extra = {}) => {
    rmSync(output, { force: true });
    rmSync(scope, { force: true });
    execFileSync('bash', ['-euo', 'pipefail', '-c', prelude + script], {
      cwd: directory,
      env: { ...gitFixtureEnvironment, SELECTED_COMPONENT: component,
        FIXTURE_REVISION: revision, MANUAL_SOURCE: revision, GITHUB_SHA: 'b'.repeat(40),
        INSTALLED_BASE: 'c'.repeat(40), GITHUB_OUTPUT: output, SCOPE_PROBE: scope,
        SCOPE_STATUS: String(scopeStatus), ANCESTOR_STATUS: '0', ...extra },
      encoding: 'utf8', stdio: 'pipe',
    });
    return Object.fromEntries(readFileSync(output, 'utf8').trim().split('\n').map((line) => {
      const separator = line.indexOf('=');
      return [line.slice(0, separator), line.slice(separator + 1)];
    }));
  };
  try {
    for (const [component, proof, expected] of [
      ['all', 1, ['core', 'extensions', 'cli', 'web']],
      ['all', 0, ['web']],
      ['web', 1, ['web']],
      ['extensions', 0, ['extensions']],
      ['backend', 0, ['core', 'extensions']],
      ['backend', 1, ['core', 'extensions']],
    ]) {
      const result = execute(component, proof);
      assert.equal(result.revision, revision);
      assert.deepEqual(JSON.parse(result.components), expected);
      if (component === 'all') {
        assert.equal(readFileSync(scope, 'utf8').trim(),
          `scripts/is-web-only-update.py --base ${'c'.repeat(40)} --revision ${revision}`);
      } else {
        assert.throws(() => readFileSync(scope), /ENOENT/);
      }
    }
    for (const component of ['core', 'cli', 'unknown', 'web,extensions', 'web\ncomponents=["core"]']) {
      assert.throws(() => execute(component), (error) =>
        error.status === 1 && error.stderr.includes('component must be all, backend, web or extensions'));
      assert.doesNotMatch(readFileSync(output, 'utf8'), /^components=/m);
    }
    assert.throws(() => execute('web', 1, { MANUAL_SOURCE: 'not-a-sha' }));
    assert.throws(() => execute('extensions', 1, { MANUAL_SOURCE: 'd'.repeat(40) }));
    assert.throws(() => execute('extensions', 1, { ANCESTOR_STATUS: '1' }));
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test('Core archives require exact OpenRouter streaming and wallet tests from the frozen checkout', () => {
  const build = workflow('microservice-distribution').split('  build:\n')[1];
  const title = '      - name: Require OpenRouter streaming and wallet receipts for the Core archive';
  const gate = build.split(title)[1]?.split('      - name:')[0];
  assert.ok(gate, 'Core stream and wallet gate is missing');
  assert.match(gate, /if: matrix\.component == 'core'/);
  assert.match(gate, /set -euo pipefail/);
  assert.match(gate, /cargo \+1\.100\.0 test --locked .* -- --exact /);
  assert.ok(gate.includes('grep -Fx -- "test $name ... ok" "$log"'));
  for (const name of [
    'openrouter_repeated_finish_carries_authoritative_usage_once',
    'openrouter_tool_stream_rejects_malformed_arguments_usage_and_conflicting_finish',
    'openrouter_stream_usage_tail_settles_once_through_chat_gateway',
    'openrouter_fragmented_tool_and_repeated_finish_capture_once',
    'prepared_contract_tier_cache_maximum_and_reasoning_use_frozen_terms',
    'malformed_tool_json_with_usage_and_done_remains_frozen',
  ]) assert.ok(gate.includes(name), name);
  // Compatibility tests must execute on the exact frozen source, not only in a
  // separately dispatched, potentially older workflow. Both matrices drive real
  // TCP HTTP and a disposable ledger; the image path must not be skipped.
  for (const name of [
    'relay::request_wire::tests::extensions_are_removed_from_all_four_wire_envelopes_but_payloads_are_not',
    'relay::request_wire::tests::standard_unsupported_controls_and_malformed_known_values_stay_visible',
    'relay::request_wire::tests::arbitrary_tool_payloads_and_schema_order_are_opaque',
    'relay::request_wire::tests::current_responses_controls_do_not_disappear_as_extensions',
    'relay::request_wire::tests::gemini_documented_snake_case_is_canonical_and_conflicts_fail',
    'model_http::input_api::contract::tests::input_only_ignores_extensions_and_retains_standard_controls',
    'model_http::image_api::tests::image_api_ignores_extensions_without_dropping_standard_controls',
    'model_http::audio::http::tests::audio_chat_ignores_extensions_without_dropping_audio_or_controls',
    'relay::vision_tests::vision_inline_images_convert_to_all_four_protocols_in_order',
    'relay::vision_tests::vision_responses_detail_survives_openai_conversion_and_rejects_loss',
  ]) assert.ok(gate.includes('require_test ' + name + ' --lib'), name);
  for (const name of ['text', 'image']) {
    assert.ok(gate.includes('require_test portable_matrix::public_four_by_four_' + name +
      '_json_and_sse --test native_model_http'), name);
  }
  for (const boundary of [
    '      - name: Build and inspect an independent preview archive',
    '      - name: Preserve preview archives only',
  ]) assert.ok(build.indexOf(title) < build.indexOf(boundary), boundary);
});

test('Manual qualification verifies Core and Extensions', () => {
  const source = workflow('core-protocol');
  const triggers = source.match(/^on:\n((?:[ \t]+[^\n]*\n)+)/m)?.[1];
  assert.deepEqual([...triggers.matchAll(/^  ([\w-]+):/gm)].map((match) => match[1]).sort(),
    ['schedule', 'workflow_call', 'workflow_dispatch']);
  for (const command of ['cargo clippy --locked --all-targets --keep-going -- -D warnings', 'cargo test --locked --all-targets',
    'go mod verify', 'go vet ./...', 'go test -race', 'scripts/test-core-rpc-docker.py', 'scripts/test-core-boundaries.py',
    'scripts/test-local-release-tests.py', 'scripts/generate-core-protocol.sh --check',
    'services/extensions/internal/modules/store/pgtest', 'go test -mod=readonly -race',
    'contracts/proto/tests/process_recovery.py', 'LMM_RELAY_EXTENSION_BIN']) {
    assert.ok(source.includes(command), command);
  }
  assert.match(source, /python3 -B scripts\/test-core-rpc-docker\.py --output-root "\$evidence"/);
  assert.match(source, /core-rpc-docker-evidence-readable/);
  assert.doesNotMatch(source, /runner\.temp \}\}\/core-rpc-docker-evidence\n/);
  assert.match(source, /services:\n      postgres:/);
  assert.match(source, /DATABASE_URL: postgres:\/\/postgres:postgres@127\.0\.0\.1:5432\/postgres/);
  assert.match(source, /working-directory: services\/extensions/);
  assert.doesNotMatch(source, /continue-on-error:|apps\/extensions-go/);
});

test('obsolete database upgrade tooling is not an alternate installation path', () => {
  for (const path of ['scripts/deploy-systemd.py', 'scripts/deploy-shared-postgres.py',
    'scripts/ci/qualify-go-migration-startup.sh', 'packaging/common/lmm-api/migration-compatibility.env']) {
    assert.throws(() => read(path), /ENOENT/, path);
  }
  assert.throws(() => read('.env.example'), /ENOENT/);
  for (const path of ['config/core.example.toml', 'config/extensions.example.toml']) {
    const sample = read(path);
    assert.match(sample, /version = 1/);
    assert.match(sample, /\/etc\/lmm\.conf\.d\/secrets\//);
    assert.doesNotMatch(sample, /SQL_DSN=|SESSION_SECRET=|SKIP_64BIT_QUOTA_SCHEMA_CHECK/);
  }
  for (const path of ['README.md', 'README_EN.md', 'docs/development.md']) {
    const text = read(path);
    assert.doesNotMatch(text, /Startup applies schema migrations by default|服务启动时默认执行数据库迁移/);
    assert.match(text, /init-db/);
  }
});

test('S11 snapshots are manual read-only sources, not automatic Git writers', () => {
  const source = workflow('s11-source-snapshot');
  assert.match(source, /on:\n  workflow_dispatch:/);
  assert.match(source, /permissions:\n  contents: read/);
  assert.match(source, /persist-credentials: false/);
  assert.match(source, /github\.repository == 'TokenNotIncluded\/lmm-api-source' && github\.ref == 'refs\/heads\/main'/);
  assert.match(source, /ref: \$\{\{ github\.sha \}\}/);
  assert.match(source, /git bundle create/);
  assert.match(source, /git submodule update --init -- apps\/cli/);
  assert.doesNotMatch(source, /contents: write|GH_TOKEN|github\.token|s11-rebase\.py|git push|refs\/pull\//);
});

test('S11 bundles restore the selected source and pinned CLI after main advances', (t) => {
  const directory = mkdtempSync(join(tmpdir(), 'lmm-snapshot-'));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  const env = {
    ...gitFixtureEnvironment, GIT_CONFIG_GLOBAL: '/dev/null', GIT_CONFIG_NOSYSTEM: '1', GIT_ALLOW_PROTOCOL: 'file',
    GIT_AUTHOR_NAME: 'Snapshot test', GIT_AUTHOR_EMAIL: 'snapshot@example.test',
    GIT_COMMITTER_NAME: 'Snapshot test', GIT_COMMITTER_EMAIL: 'snapshot@example.test',
  };
  const run = (cwd, command, args, extraEnv = {}) => execFileSync(command, args, {
    cwd, env: { ...env, ...extraEnv }, encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'],
  }).trim();
  const git = (cwd, ...args) => run(cwd, 'git', args);
  const commit = (cwd, text) => {
    writeFileSync(join(cwd, 'README.md'), text);
    git(cwd, 'add', '.');
    git(cwd, 'commit', '-qm', text);
    return git(cwd, 'rev-parse', 'HEAD');
  };
  const cli = join(directory, 'cli');
  const source = join(directory, 'source');
  for (const repo of [cli, source]) {
    mkdirSync(repo);
    git(repo, 'init', '-q', '-b', 'main');
  }
  const cliRevision = commit(cli, 'pinned CLI');
  git(source, 'submodule', 'add', cli, 'apps/cli');
  const revision = commit(source, 'selected source');
  commit(cli, 'later CLI');
  const laterRevision = commit(source, 'later source');
  const checkout = join(directory, 'checkout');
  git(directory, 'clone', '-q', '--no-hardlinks', source, checkout);
  git(checkout, 'checkout', '-q', '--detach', revision);
  const snapshot = workflow('s11-source-snapshot');
  const init = snapshot.match(/        run: (git submodule update[^\n]+)/)[1];
  const script = snapshot.match(/        run: \|\n([\s\S]*?)(?=      - uses:)/)[1]
    .replace(/^          /gm, '');
  run(checkout, 'bash', ['-e', '-c', init]);
  const workflowEnv = { GITHUB_SHA: revision, GITHUB_REPOSITORY: 'TokenNotIncluded/lmm-api-source', RUNNER_TEMP: directory };
  run(checkout, 'bash', ['-e', '-c', script], workflowEnv);
  const output = join(directory, 's11-sources');
  run(output, 'sha256sum', ['--check', 'SHA256SUMS']);
  for (const [bundle, expected] of [['source', revision], ['cli', cliRevision]]) {
    const restored = join(directory, `restored-${bundle}`);
    git(directory, 'clone', '-q', join(output, `${bundle}.bundle`), restored);
    assert.equal(git(restored, 'rev-parse', 'HEAD'), expected);
  }
  assert.equal(readFileSync(join(output, 'refs.txt'), 'utf8'),
    `TokenNotIncluded/lmm-api-source ${revision}\n${cli} ${cliRevision}\n`);
  assert.throws(() => run(checkout, 'bash', ['-e', '-c', script], { ...workflowEnv, GITHUB_SHA: laterRevision }));
  git(join(checkout, 'apps/cli'), 'checkout', '-q', 'main');
  assert.throws(() => run(checkout, 'bash', ['-e', '-c', script], workflowEnv));
});

test('independent check failures do not skip the Go host required by Rust tests', () => {
  const source = workflow('core-protocol');
  assert.match(source, /name: Build actual Go host for Rust stream isolation\n        if: \$\{\{ !cancelled\(\) \}\}/);
  assert.match(source, /scripts\/test_core_rpc_fixture\.py -v/);
  assert.match(source, /tests\/payments\/test_verify_live_discovery\.py -v/);
  assert.doesNotMatch(source, /LMM_CORE_DATABASE_URL_SECRET_FILE|LMM_CORE_WORKER_THREADS/);
});

test('Core CI uses the same pinned PostgreSQL catalog as the RPC fixture', () => {
  const source = workflow('core-protocol');
  const ciImage = source.match(/services:\n      postgres:\n        image: (\S+)/)?.[1];
  const rpcImage = read('deployment/docker/compose.identity.yml')
    .match(/^    image: (postgres:\S+)/m)?.[1];
  assert.match(rpcImage ?? '', /^postgres:18-alpine@sha256:[a-f0-9]{64}$/);
  assert.equal(ciImage, rpcImage, 'reviewed catalog checks require the same PostgreSQL image');
});

test('native package uploads keep the explicit package evidence inventory', () => {
  const source = workflow('linux-packages');
  const upload = source.split('      - name: Preserve preview packages and scoped evidence, never publish\n')[1];
  const paths = upload?.match(/          path: \|\n((?:            .+\n)+)/)?.[1];
  assert.ok(paths, 'the native package artifact must enumerate reviewed paths');
  assert.deepEqual(paths.trim().split('\n').map((path) => path.trim()), [
    '${{ steps.packages.outputs.paths }}',
    'out/evidence/revision.txt',
    'out/evidence/nfpm-version.txt',
    'out/evidence/install-matrix.txt',
    'out/evidence/image-digests.txt',
    'out/evidence/extensions-elf.txt',
  ]);
  assert.match(source, /readelf --wide --program-headers --dynamic out\/extensions\/lmm-extensions/);
  assert.match(source, /cmp out\/extensions\/lmm-extensions out\/extensions-musl\/lmm-extensions/);
});

test('automatic Core checks partition every Rust target across independent runners', () => {
  const source = workflow('core-protocol');
  assert.match(source, /split_rust_targets:[\s\S]*?type: boolean\n        default: false/);
  assert.ok(source.includes('scheduled_needed: ${{ steps.schedule.outputs.needed }}'));
  assert.match(source, /fail-fast: false\n      matrix:\n        targets: .*\(inputs\.split_rust_targets \|\| needs\.cadence\.outputs\.scheduled_needed == 'true'\) && '\["unit","model-unit","model-responses","schema-identity","integration-1","integration-2","integration-3","integration-4"\]' \|\| '\["all"\]'/);
  assert.ok(source.includes('RUST_TARGET_GROUP: ${{ matrix.targets }}'));
  assert.match(source, /timeout-minutes: 150/);
  assert.doesNotMatch(source, /continue-on-error:/);
  const executor = source.match(/run_tests\(\) \{[\s\S]*?case "\$RUST_TARGET_GROUP" in[\s\S]*?\besac\b/)?.[0];
  assert.ok(executor);
  const selector = source.match(
    /      - name: Select Cargo integration targets\n[\s\S]*?        run: \|\n([\s\S]*?)(?=      - name:)/
  )?.[1];
  assert.ok(selector);
  assert.match(source, /mapfile -t targets < "\$RUNNER_TEMP\/core-integration-targets"\n\s+cargo test --locked --no-run "\$\{targets\[@\]\}"/);
  const metadata = {packages: [
    {name: 'lmm-core', targets: [
      ...['delta', 'alpha', 'gamma', 'beta', 'epsilon'].map(name => ({kind: ['test'], name})),
      {kind: ['lib'], name: 'lmm_core'},
      {kind: ['bench'], name: 'named_benchmark'},
    ]},
    {name: 'another-crate', targets: [{kind: ['test'], name: 'foreign'}]},
  ]};
  const stub = 'cargo() { if [[ $1 == metadata ]]; then printf "%s\\n" "$METADATA"; else printf "%s\\n" "$*"; fi; }\n';
  function calls(group, targets = metadata) {
    const temp = mkdtempSync(join(tmpdir(), 'lmm-ci-target-test-'));
    try {
      const select = group.startsWith('integration-') ? selector : '';
      return execFileSync('bash', ['-euo', 'pipefail', '-c', stub + select + executor], {
        env: {
          ...process.env, RUST_TARGET_GROUP: group, RUNNER_TEMP: temp,
          METADATA: JSON.stringify(targets),
        },
        stdio: ['ignore', 'pipe', 'pipe'],
        encoding: 'utf8',
      }).trim().split('\n').map(line => line.split(' --skip synthetic_live_proof')[0]);
    } finally {
      rmSync(temp, { recursive: true });
    }
  }
  const runner = 'test --locked --no-fail-fast ';
  assert.deepEqual(calls('all'), [runner + '--all-targets --']);
  assert.deepEqual(calls('unit'), [
    runner + '--lib -- --skip model_http:: --skip core_schema:: --skip identity::',
    runner + '--bins --examples --bench named_benchmark --',
  ]);
  assert.deepEqual(calls('unit', { packages: [{ name: 'lmm-core', targets: [] }] }).slice(1),
    [runner + '--bins --examples --']);
  assert.deepEqual(calls('model-unit'), [runner + '--lib -- model_http:: --skip model_http::responses_']);
  assert.deepEqual(calls('model-responses'), [runner + '--lib -- model_http::responses_']);
  assert.match(source, /cargo build --locked --bin lmm-core\n\s+cargo test --locked --lib --no-run/);
  assert.deepEqual(calls('schema-identity'), [runner + '--lib -- core_schema:: identity:: --skip model_http::']);
  assert.deepEqual(calls('integration-1'), [runner + '--test alpha --test gamma --']);
  assert.deepEqual(calls('integration-2'), [runner + '--test beta --']);
  assert.deepEqual(calls('integration-3'), [runner + '--test delta --']);
  assert.deepEqual(calls('integration-4'), [runner + '--test epsilon --']);
  assert.throws(() => calls('unknown'), { status: 1 });
});

test('Core CI freezes the process binary and private root before running all Rust tests', () => {
  const source = workflow('core-protocol');
  const block = source.match(/      - name: Rust checks and real database tests\n([\s\S]*?)(?=      - name:)/)?.[1];
  assert.ok(block, 'the Rust database test step must exist');
  const compileStep = source.indexOf('id: rust_test_compile');
  const lint = source.indexOf('cargo clippy --locked --all-targets --keep-going -- -D warnings');
  assert.ok(lint >= 0 && lint < compileStep, 'a lint failure must not suppress the build and database tests');
  const compile = source.indexOf('cargo test --locked --all-targets --no-run --message-format=json');
  const upload = source.indexOf('name: Preserve compiled commerce acceptance driver');
  const executeStep = source.indexOf('name: Rust checks and real database tests');
  assert.ok(compileStep >= 0 && compile > compileStep && upload > compile && executeStep > upload,
    'compile once and retain its driver before executing the database tests');
  assert.equal(source.split('cargo test --locked --all-targets --no-run').length - 1, 1);
  const driver = source.match(/      - name: Preserve compiled commerce acceptance driver\n([\s\S]*?)(?=      - name:)/)?.[1];
  assert.ok(driver, 'the compiled acceptance driver must be preserved');
  assert.match(block, /if: \$\{\{ !cancelled\(\) && steps\.rust_test_compile\.outcome == 'success' \}\}/);
  assert.match(driver, /if: \$\{\{ !cancelled\(\) && \(matrix\.targets == 'all' \|\| matrix\.targets == 'unit'\) && steps\.rust_test_compile\.outcome == 'success' \}\}/);
  assert.match(driver, /name: commerce-acceptance-driver-\$\{\{ github\.sha \}\}-\$\{\{ github\.run_id \}\}\n/);
  assert.match(source, /name: Preserve source before checks\n\s+if: \$\{\{ matrix\.targets == 'all' \|\| matrix\.targets == 'unit' \}\}/);
  const binary = block.indexOf('LMM_MODEL_PROCESS_CORE_BIN="$(realpath target/debug/lmm-core)"');
  const hash = block.indexOf('LMM_MODEL_PROCESS_CORE_SHA256="$(sha256sum "$LMM_MODEL_PROCESS_CORE_BIN"');
  const root = block.indexOf('LMM_MODEL_PROCESS_ROOT="$(mktemp -d "$process_evidence_root/model-XXXXXXXX")"');
  const exported = block.indexOf('export LMM_MODEL_PROCESS_CORE_BIN LMM_MODEL_PROCESS_CORE_SHA256 LMM_MODEL_PROCESS_ROOT');
  const execute = block.indexOf('cargo test --locked --no-fail-fast "$@"');
  assert.ok(binary >= 0 && hash > binary && root > hash
    && exported > root && execute > exported, 'freeze inputs after compiling, before executing');
  // Each omitted Cargo invocation still has a required owning runner.
  assert.deepEqual(
    [...block.matchAll(/--skip (\w+)(?=\s)/g)].map((match) => match[1]),
    ['synthetic_live_proof_crosses_core_go_processes_and_posts_once',
      'offline_financial_import_contracts_and_postgres'],
  );
  assert.doesNotMatch(block, /--exclude|--ignored|continue-on-error|\|\|\s*true/);
});

test('Core CI isolates independent process evidence and cluster-wide role snapshots', () => {
  const source = workflow('core-protocol');
  assert.match(source, /RUST_TEST_THREADS: "1"/);
  const block = source.match(/      - name: Rust checks and real database tests\n([\s\S]*?)(?=      - name:)/)?.[1];
  assert.ok(block);
  const execute = block.indexOf('cargo test --locked --no-fail-fast "$@"');
  for (const name of [
    'LMM_CONTINUITY_DEV_ARTIFACTS',
    'COMPACT_INDEPENDENT_ARTIFACTS',
    'RESPONSES_CONTINUITY_INDEPENDENT_ARTIFACTS',
    'RESPONSES_CONTINUITY_REVIEW_ARTIFACTS',
    'LMM_WS_ARTIFACTS',
  ]) {
    const assigned = block.indexOf(name + '="$(mktemp -d "$process_evidence_root/');
    const exported = block.split('\n').findIndex((line) =>
      line.trimStart().startsWith('export ') && line.split(/\s+/).includes(name));
    assert.ok(assigned >= 0 && assigned < execute, name + ' requires a new private directory before execution');
    assert.ok(exported >= 0, name + ' must reach the test process');
  }
  assert.match(block, /LMM_WS_CORE_BINARY="\$LMM_MODEL_PROCESS_CORE_BIN"/);
  assert.match(block, /export LMM_WS_ARTIFACTS LMM_WS_CORE_BINARY/);
  assert.match(block, /process_evidence_root="\$\(mktemp -d "\$RUNNER_TEMP\/core-process-evidence-XXXXXXXX"\)"/);
  assert.match(source, /\$\{\{ runner.temp \}\}\/core-process-evidence-\*/);
});

test('preserved migration executors build only on integration or full test hosts', () => {
  const source = workflow('core-protocol');
  assert.match(source, /name: Build the preserved migration executors\n        if: \$\{\{ !cancelled\(\) && \(startsWith\(matrix.targets, 'integration'\) \|\| matrix.targets == 'all'\) \}\}/);
  assert.match(source, /integration-\[1-4\]\)/);
  assert.match(source, /run_tests --all-targets --/);
});

test('externally owned payment live case remains required through its real runner', () => {
  const source = workflow('core-protocol');
  assert.match(source, /--skip synthetic_live_proof_crosses_core_go_processes_and_posts_once/);
  assert.match(source, /name: Synthetic payment live process through owning runner\n        if: \$\{\{ !cancelled\(\) && \(matrix.targets == 'integration-1' \|\| matrix.targets == 'all'\) \}\}\n        run: python3 -B scripts\/ci-payment-live.py/);
  assert.match(source, /payment-live\/evidence\/result.json/);
  const script = read('scripts/ci-payment-live.py');
  assert.ok(script.indexOf('frozen = live.v.sources()') < script.indexOf('build = subprocess.run('));
  assert.match(script, /"--test", "payments_live_process", "--no-run", "--message-format=json"/);
  assert.match(script, /len\(matches\) != 1/);
  assert.match(script, /live.v.sources\(\) != frozen/);
  assert.match(script, /"--compiled-inputs", str\(inputs\)/);
  assert.match(script, /live.sha\(binary\)/);
  assert.match(script, /return subprocess.run\(command, cwd=ROOT, env=env\).returncode/);
  assert.doesNotMatch(script, /LMM_LIVE_PROCESS_ROOT|owner.json/);
});

test('financial and RPC acceptance run independently and remain required in Core CI', () => {
  const source = workflow('core-protocol');
  const [rust, remainder] = source.split('\n  financial-import:\n');
  const [financial, afterFinancial] = remainder.split('\n  rpc:\n');
  const [rpc] = afterFinancial.split(/\n  [\w-]+:\n/, 1);
  assert.doesNotMatch(rust, /run: .*test-core-rpc-docker/);
  const [dispatch, called] = source.split('  workflow_call:');
  assert.match(dispatch, /browser_only:\n[^\n]*\n        type: boolean\n        default: false/);
  assert.doesNotMatch(called.split('\npermissions:')[0], /browser_only:/);
  const protocol = rust.split('\n  protocol:\n')[1].split(/\n  [\w-]+:\n/, 1)[0];
  for (const job of [protocol, financial, rpc]) {
    assert.match(job, /^    needs: cadence$/m);
    assert.ok(job.includes("    if: ${{ needs.cadence.outputs.needed == 'true' && !inputs.browser_only }}\n"));
    assert.equal([...job.matchAll(/^    (?:if|needs):/gm)].length, 2);
    assert.match(job, /runs-on: ubuntu-24\.04/);
    assert.doesNotMatch(job, /continue-on-error:/);
  }
  assert.match(financial, /bash scripts\/install-ci-postgresql18\.sh/);
  assert.match(financial, /docker pull postgres:18-alpine@sha256:[0-9a-f]{64}/);
  assert.match(financial, /LMM_FINANCIAL_PG_TEST: "1"\n        run: python3 -B scripts\/run-reviewed-financial-tests\.py/);
  assert.match(rpc, /run: \|[\s\S]*python3 -B scripts\/test-core-rpc-docker\.py/);
});
