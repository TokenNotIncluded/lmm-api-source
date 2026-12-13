#!/usr/bin/env python3
"""Exercise the native management route snippet against local HTTP stubs."""
import http.client
import http.server
import json
import pathlib
import shutil
import signal
import socket
import subprocess
import tempfile
import threading
import time
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
TEMPLATE = ROOT / 'deployment/native/templates/native-management-locations.conf'
PLUGINS = ROOT / 'deployment/native/templates/native-plugin-settings-locations.conf'
RANKINGS = ROOT / 'deployment/native/templates/native-rankings-locations.conf'


def backend(name):
    class Handler(http.server.BaseHTTPRequestHandler):
        def handle_call(self):
            body = self.rfile.read(int(self.headers.get('Content-Length', '0')))
            value = dict(backend=name, method=self.command, path=self.path,
                         authorization=self.headers.get('Authorization'), body=body.decode(),
                         policy_path=self.headers.get('X-Test-Policy-Path'))
            self.server.calls.append(value)
            raw = json.dumps(value).encode()
            self.send_response(200)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', str(len(raw)))
            self.end_headers()
            if self.command != 'HEAD':
                self.wfile.write(raw)

        do_GET = do_HEAD = do_PATCH = do_PUT = do_POST = do_DELETE = handle_call

        def log_message(self, *_args):
            pass
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    server.calls = []
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server


@unittest.skipUnless(shutil.which('nginx'), 'local nginx is required')
class NativeRouteFixture(unittest.TestCase):
    api_fallback = ''

    @classmethod
    def setUpClass(cls):
        cls.directory = tempfile.TemporaryDirectory(prefix='lmm-management-routes-')
        cls.path = pathlib.Path(cls.directory.name)
        cls.core, cls.go = backend('core'), backend('go')
        with socket.socket() as listener:
            listener.bind(('127.0.0.1', 0))
            cls.port = listener.getsockname()[1]
        snippet = TEMPLATE.read_text().replace('127.0.0.1:3101', f'127.0.0.1:{cls.core.server_port}')
        (cls.path / 'routes.conf').write_text('\n'.join((snippet, RANKINGS.read_text(), PLUGINS.read_text())))
        config = (
            f'daemon off; master_process off; error_log {cls.path}/error.log notice; '
            f'pid {cls.path}/nginx.pid; events {{worker_connections 64;}} '
            f'http {{access_log off; client_body_temp_path {cls.path}/client-body; '
            f'proxy_temp_path {cls.path}/proxy; fastcgi_temp_path {cls.path}/fastcgi; '
            f'uwsgi_temp_path {cls.path}/uwsgi; scgi_temp_path {cls.path}/scgi; '
            f'server {{listen 127.0.0.1:{cls.port}; '
            f'root {cls.path}; include {cls.path}/routes.conf; '
            'set $lmm_access_policy_original_uri 0; '
            'location @lmm_extensions_backend {proxy_set_header X-Test-Policy-Path $lmm_access_policy_original_uri; '
            f'proxy_pass http://127.0.0.1:{cls.go.server_port};}} '
            f'{cls.api_fallback} '
            'location ^~ /core/ {return 503;} location / {return 418;} } }')
        (cls.path / 'nginx.conf').write_text(config)
        args = [shutil.which('nginx'), '-p', str(cls.path), '-c', str(cls.path / 'nginx.conf')]
        checked = subprocess.run(args + ['-t'], capture_output=True)
        if checked.returncode:
            raise RuntimeError(checked.stderr.decode())
        cls.process = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            try:
                if cls.request('GET', '/')[0] == 418:
                    return
            except OSError:
                pass
            if cls.process.poll() is not None:
                raise RuntimeError('fixture nginx exited')
            time.sleep(0.03)
        raise RuntimeError('fixture nginx did not start')

    @classmethod
    def tearDownClass(cls):
        cls.process.send_signal(signal.SIGQUIT)
        cls.process.communicate(timeout=5)
        for server in (cls.core, cls.go):
            server.shutdown()
            server.server_close()
        cls.directory.cleanup()

    @classmethod
    def request(cls, method, path, body=None, *, headers=None):
        connection = http.client.HTTPConnection('127.0.0.1', cls.port, timeout=3)
        if headers is None:
            headers = {'Authorization':'Bearer synthetic-native-route-session',
                       'Content-Type':'application/json'}
        connection.request(method, path, body=body, headers=headers)
        response = connection.getresponse()
        status, raw = response.status, response.read()
        connection.close()
        return status, raw


class NativeManagementRoutes(NativeRouteFixture):
    def test_exact_routes_preserve_method_uri_session_and_body(self):
        for method, path, target in (
            ('GET', '/api/option/assistant-model', 'core'),
            ('PUT', '/api/option/assistant-model', 'core'),
            ('GET', '/api/option/epay/config', 'go'),
            ('GET', '/api/admin/acquisition/report?from=1&to=2', 'go'),
            ('GET', '/api/admin/acquisition/funnel', 'go'),
            ('GET', '/api/admin/acquisition/visitors', 'go'),
            ('GET', '/api/admin/acquisition/links', 'go'),
            ('GET', '/api/option/payment-gateways/config', 'go'),
            ('POST', '/api/option/waffo-pancake/catalog', 'go'),
            ('POST', '/api/option/waffo-pancake/pair', 'go'),
            ('POST', '/api/option/waffo-pancake/save', 'go'),
            ('GET', '/api/option/waffo-pancake/config', 'go'),
            ('GET', '/api/rankings?period=week', 'go'),
            ('GET', '/api/rankings/users?period=week', 'go'),
            ('GET', '/core/v1/admin/user-access/17?view=current', 'core'),
            ('PATCH', '/core/v1/admin/user-access/17', 'core'),
            ('GET', '/core/v1/admin/user-access/17/group-options', 'core'),
            ('GET', '/core/v1/payment-gateways/epay', 'core'),
            ('PUT', '/core/v1/payment-gateways/epay/5004', 'core'),
        ):
            with self.subTest(method=method, path=path):
                body = '{"expected_revision":"synthetic"}' if method in ('PATCH','PUT','POST') else None
                status, raw = self.request(method, path, body)
                self.assertEqual(status, 200)
                actual = json.loads(raw)
                self.assertEqual(actual['backend'], target)
                self.assertEqual(actual['method'], method)
                self.assertEqual(actual['path'], path)
                self.assertEqual(actual['body'], body or '')
                self.assertEqual(actual['authorization'], 'Bearer synthetic-native-route-session')

    def test_acquisition_routes_preserve_policy_and_consent_boundaries(self):
        for resource, allowed in (
            ('visit', ('POST',)),
            ('consent', ('POST', 'DELETE')),
            ('self-report', ('GET', 'PUT', 'DELETE')),
        ):
            path = '/api/acquisition/' + resource
            for method in ('GET', 'POST', 'PUT', 'DELETE', 'PATCH', 'OPTIONS'):
                with self.subTest(method=method, path=path):
                    body = '{"fixture":true}' if method in ('POST', 'PUT') else None
                    before = len(self.go.calls)
                    status, raw = self.request(method, path + '?source=test', body)
                    if method not in allowed:
                        self.assertEqual(status, 418 if method == 'OPTIONS' else 405)
                        self.assertEqual(len(self.go.calls), before)
                        continue
                    self.assertEqual(status, 200)
                    self.assertEqual(json.loads(raw), {
                        'backend': 'go', 'method': method, 'path': path + '?source=test',
                        'body': body or '', 'policy_path': path,
                        'authorization': 'Bearer synthetic-native-route-session',
                    })
            self.assertEqual(self.request('POST', path + '/unowned')[0], 418)

    def test_checkin_routes_preserve_credentials_queries_and_method_boundary(self):
        for method, path, body in (
            ('GET', '/api/checkin/capabilities', None),
            ('GET', '/api/user/checkin?month=2026-11', None),
            ('POST', '/api/user/checkin', '{"challenge_id":"fixture"}'),
            ('POST', '/api/user/checkin/challenges', '{"operation_key":"fixture"}'),
        ):
            with self.subTest(method=method, path=path):
                status, raw = self.request(method, path, body)
                self.assertEqual(status, 200)
                self.assertEqual(json.loads(raw), {
                    'backend': 'go', 'method': method, 'path': path,
                    'authorization': 'Bearer synthetic-native-route-session',
                    'body': body or '', 'policy_path': path.split('?')[0],
                })
        before = len(self.go.calls)
        for method, path, status in (
            ('POST', '/api/checkin/capabilities', 405),
            ('PUT', '/api/user/checkin', 405),
            ('GET', '/api/user/checkin/challenges', 405),
            ('OPTIONS', '/api/user/checkin/challenges', 418),
            ('POST', '/api/user/checkin/challenges/unowned', 418),
        ):
            with self.subTest(method=method, path=path):
                self.assertEqual(self.request(method, path)[0], status)
        self.assertEqual(len(self.go.calls), before)

    def test_console_reads_reach_their_extensions_with_original_uri(self):
        routes = (
            ('GET', '/api/assistant/support/self?conversation_id=0', None),
            ('GET', '/api/assistant/support/eligibility', None),
            ('GET', '/api/user/self/onboarding/todo', None),
            ('PATCH', '/api/user/self/onboarding/todo', '{"dismissed":true}'),
            ('GET', '/api/scripts', None),
        )
        for method, path, body in routes:
            with self.subTest(method=method, path=path):
                status, raw = self.request(method, path, body)
                self.assertEqual(status, 200)
                self.assertEqual(json.loads(raw), {
                    'backend': 'go', 'method': method, 'path': path,
                    'authorization': 'Bearer synthetic-native-route-session',
                    'body': body or '', 'policy_path': path.split('?')[0],
                })
        before = len(self.go.calls)
        for path in {path.split('?')[0] for _, path, _ in routes}:
            self.assertEqual(self.request('OPTIONS', path)[0], 418)
            self.assertEqual(self.request('POST', path)[0], 405)
            self.assertEqual(self.request('GET', path + '/unowned')[0], 418)
        self.assertEqual(len(self.go.calls), before)

    def test_store_and_assistant_settings_reach_extensions_with_original_identity(self):
        store = '/api/store/product-link-presets'
        assistant = '/api/assistant/settings/model-route'
        for method, path, body in (
            ('PUT', store, '{"presets":[]}'),
            ('GET', assistant, None),
            ('PUT', assistant, '{"group":"default","model":"example","revision":1}'),
        ):
            with self.subTest(method=method, path=path):
                status, raw = self.request(method, path, body)
                self.assertEqual(status, 200)
                self.assertEqual(json.loads(raw), {
                    'backend': 'go', 'method': method, 'path': path,
                    'authorization': 'Bearer synthetic-native-route-session',
                    'body': body or '', 'policy_path': path,
                })
                status, raw = self.request(method, path, body, headers={})
                self.assertEqual(status, 200)
                self.assertIsNone(json.loads(raw)['authorization'])
        before = len(self.go.calls)
        for method, path, expected in (
            ('GET', store, 405), ('HEAD', store, 405), ('POST', store, 405),
            ('OPTIONS', store, 418), ('PATCH', assistant, 405),
            ('POST', assistant, 405), ('OPTIONS', assistant, 418),
            ('PUT', store + '/child', 418), ('GET', assistant + '-archive', 418),
        ):
            with self.subTest(method=method, path=path):
                self.assertEqual(self.request(method, path)[0], expected)
        self.assertEqual(len(self.go.calls), before)

    def test_public_legal_documents_preserve_method_policy_path_and_language(self):
        for path in ('/api/user-agreement', '/api/privacy-policy', '/api/refund-policy'):
            for method in ('GET', 'HEAD'):
                for query in ('', '?lang=en', '?lang=zh', '?lang=zh-Hant'):
                    with self.subTest(path=path, method=method, query=query):
                        before = len(self.go.calls)
                        status, raw = self.request(method, path + query, headers={})
                        self.assertEqual(status, 200)
                        self.assertEqual(len(self.go.calls), before + 1)
                        call = self.go.calls[-1]
                        self.assertEqual((call['method'], call['path'], call['policy_path']),
                                         (method, path + query, path))
                        self.assertIsNone(call['authorization'])
                        self.assertEqual(raw, b'' if method == 'HEAD' else json.dumps(call).encode())

            before = len(self.go.calls)
            for method in ('POST', 'PUT', 'PATCH', 'DELETE', 'OPTIONS'):
                with self.subTest(path=path, method=method):
                    self.assertEqual(self.request(method, path, headers={})[0], 405)
            for other in (path + '/', path + '/preview', path + '-archive', path[4:]):
                with self.subTest(path=other):
                    self.assertEqual(self.request('GET', other, headers={})[0], 418)
            self.assertEqual(len(self.go.calls), before)

    def test_wallet_presets_preserve_the_user_session_and_policy_path(self):
        root = '/api/user/payments/presets'
        routes = [('GET', root, '?view=current', None)]
        routes += [('PUT', f'{root}/{currency}', '', '{"amounts_minor":["100","500"]}')
                   for currency in ('USD', 'CNY', 'EUR', 'LDC', 'USDC')]
        for method, path, query, body in routes:
            with self.subTest(method=method, path=path):
                status, raw = self.request(method, path + query, body)
                self.assertEqual(status, 200)
                self.assertEqual(json.loads(raw), {
                    'backend': 'go', 'method': method, 'path': path + query,
                    'authorization': 'Bearer synthetic-native-route-session',
                    'body': body or '', 'policy_path': path,
                })
        before = len(self.go.calls)
        for method, path, expected in (
            ('PUT', root, 405), ('POST', root, 405), ('HEAD', root, 405),
            ('GET', root + '/USD', 405), ('POST', root + '/USD', 405),
            ('PUT', root + '/', 404), ('PUT', root + '/GBP', 404),
            ('PUT', root + '/usd', 404), ('PUT', root + '/USD/history', 404),
            ('GET', root + '-archive', 418),
        ):
            with self.subTest(method=method, path=path):
                self.assertEqual(self.request(method, path)[0], expected)
        self.assertEqual(len(self.go.calls), before)

    def test_unrelated_methods_ids_and_paths_are_not_forwarded(self):
        for method, path, expected in (
            ('PATCH', '/api/option/epay/config', 405),
            ('PUT', '/api/option/payment-gateways/config', 405),
            ('POST', '/api/rankings', 405),
            ('POST', '/api/rankings/users', 405),
            ('GET', '/api/rankings/other', 418),
            ('GET', '/rankings', 418),
            ('GET', '/api/option/waffo-pancake/catalog', 405),
            ('GET', '/api/option/waffo-pancake/pair', 405),
            ('GET', '/api/option/waffo-pancake/save', 405),
            ('POST', '/api/option/waffo-pancake/config', 405),
            ('GET', '/api/option/waffo-pancake/other', 418),
            ('POST', '/api/option/assistant-model', 405),
            ('GET', '/core/v1/admin/user-access', 404),
            ('POST', '/core/v1/admin/user-access/17', 405),
            ('PATCH', '/core/v1/admin/user-access/17/group-options', 405),
            ('GET', '/core/v1/admin/user-access/017/group-options', 404),
            ('GET', '/core/v1/admin/user-access/0', 404),
            ('GET', '/core/v1/admin/user-access/017', 404),
            ('GET', '/core/v1/admin/user-access/%31', 404),
            ('PATCH', '/core/v1/admin/user-access/17/roles', 404),
            ('PUT', '/core/v1/payment-gateways/epay', 405),
            ('GET', '/core/v1/payment-gateways/epay/5004', 405),
            ('PUT', '/core/v1/payment-gateways/epay/5004/enable', 404),
            ('PUT', '/core/v1/payment-gateways/epay/0', 404),
            ('GET', '/core/v1/admin/users', 503),
            ('GET', '/core/v1/payment-gateways/stripe', 503),
            ('GET', '/api/option/epay/other', 418),
        ):
            with self.subTest(method=method, path=path):
                self.assertEqual(self.request(method, path)[0], expected)



    def test_gitstore_routes_preserve_identity_and_do_not_capture_core(self):
        item = 'a' * 64
        file = 'b' * 64
        routes = (
            ('GET', '/api/gitstore/config?seller_id=17', None),
            ('GET', '/api/gitstore/products?own=true&after=fixture', None),
            ('POST', '/api/gitstore/products', '{"title":"fixture"}'),
            ('POST', '/api/gitstore/files?filename=fixture.txt&content_type=text/plain', 'private file'),
            ('POST', f'/api/gitstore/products/{item}/stock', '{"items":["private stock"]}'),
            ('POST', f'/api/gitstore/products/{item}/vouchers', '{"count":1}'),
            ('GET', f'/api/gitstore/products/{item}/quote?quantity=1&payment_method=balance', None),
            ('POST', '/api/gitstore/redeem', '{"code":"private voucher"}'),
            ('GET', '/api/gitstore/orders', None),
            ('POST', '/api/gitstore/orders', '{"request_key":"fixture"}'),
            ('GET', '/api/gitstore/orders/lookup?request_key=fixture&kind=order', None),
            ('GET', f'/api/gitstore/orders/{item}', None),
            ('POST', f'/api/gitstore/orders/{item}/retry', '{}'),
            ('GET', f'/api/gitstore/orders/{item}/files/{file}', None),
            ('GET', '/api/git-store/merchant/payment', None),
            ('PUT', '/api/git-store/merchant/payment', '{"enabled":false}'),
            ('GET', '/api/git-store/payment/epay/notify?out_trade_no=fixture&sign=fixture', None),
            ('POST', '/api/git-store/payment/epay/notify', 'out_trade_no=fixture&sign=fixture'),
        )
        for method, path, body in routes:
            with self.subTest(method=method, path=path):
                status, raw = self.request(method, path, body)
                self.assertEqual(status, 200)
                self.assertEqual(json.loads(raw), {
                    'backend': 'go', 'method': method, 'path': path,
                    'authorization': 'Bearer synthetic-native-route-session',
                    'body': body or '', 'policy_path': path.split('?')[0],
                })
        status, raw = self.request('POST', '/api/git-store/payment/epay/notify', 'sign=fixture', headers={})
        self.assertEqual(status, 200)
        self.assertIsNone(json.loads(raw)['authorization'])
        before = len(self.go.calls), len(self.core.calls)
        for method, path, expected in (
            ('POST', '/api/gitstore/config', 405),
            ('GET', '/api/gitstore/files', 405),
            ('PUT', '/api/gitstore/orders', 405),
            ('GET', '/api/gitstore/redeem', 405),
            ('POST', '/api/git-store/merchant/payment', 405),
            ('PUT', '/api/git-store/payment/epay/notify', 405),
            ('OPTIONS', '/api/gitstore/products', 418),
            ('GET', '/api/gitstore/unknown', 404),
            ('GET', '/api/gitstore/orders/not-an-id', 404),
            ('GET', f'/api/gitstore/orders/{item}/files/not-an-id', 404),
            ('GET', '/api/git-store/unknown', 404),
            ('GET', '/api/gitstore-archive/products', 418),
            ('GET', '/api/git-store-archive/merchant/payment', 418),
        ):
            with self.subTest(method=method, path=path):
                self.assertEqual(self.request(method, path)[0], expected)
        self.assertEqual((len(self.go.calls), len(self.core.calls)), before)

    def test_gitstore_private_upload_has_its_own_bounded_body_limit(self):
        body = 'x' * (17 * 1024 * 1024)
        status, raw = self.request('POST', '/api/gitstore/files?filename=fixture.txt', body)
        self.assertEqual(status, 200)
        self.assertEqual(json.loads(raw)['body'], body)
        before = len(self.go.calls)
        connection = http.client.HTTPConnection('127.0.0.1', self.port, timeout=5)
        try:
            connection.putrequest('POST', '/api/gitstore/files')
            connection.putheader('Content-Length', str(64 * 1024 * 1024 + 1))
            connection.endheaders()
            self.assertEqual(connection.getresponse().status, 413)
        finally:
            connection.close()
        self.assertEqual(len(self.go.calls), before)


    def test_gitstore_stock_json_can_wrap_the_one_mib_inventory_limit(self):
        body = json.dumps({
            'items': ['x' * 32760 + f'{index:08d}' for index in range(32)],
            'request_key': 'synthetic-stock-upload',
        })
        self.assertGreater(len(body), 1024 * 1024)
        self.assertLess(len(body), 2 * 1024 * 1024)
        status, raw = self.request('POST', '/api/gitstore/products/' + 'a' * 64 + '/stock', body)
        self.assertEqual(status, 200)
        self.assertEqual(json.loads(raw)['body'], body)


class NativeGitForumRoutes(NativeRouteFixture):
    # Match the Core fallback used by the public API server.
    api_fallback = 'location ^~ /api/ {return 404;}'

    def test_gitforum_preserves_identity_and_restricts_write_routes(self):
        post = '12345678-1234-4234-8234-123456789abc'
        version = 'a' * 40
        for method, path, body in (
            ('GET', '/api/gitforum/context?post=' + post, None),
            ('POST', '/api/gitforum/posts', '{"id":"' + post + '","title":"hello","body":"text"}'),
            ('POST', '/api/gitforum/posts/' + post + '/comments', '{"body":"reply"}'),
            ('PUT', '/api/gitforum/posts/' + post + '/like', '{"liked":true}'),
            ('PUT', '/api/gitforum/posts/' + post + '/like', '{"liked":false}'),
            ('PUT', '/api/gitforum/posts/' + post + '/status', json.dumps({'status': 'completed', 'version': version})),
            ('DELETE', '/api/gitforum/posts/' + post, json.dumps({'version': version})),
        ):
            with self.subTest(method=method, path=path):
                status, raw = self.request(method, path, body)
                self.assertEqual(status, 200)
                self.assertEqual(json.loads(raw), {
                    'backend': 'go', 'method': method, 'path': path,
                    'authorization': 'Bearer synthetic-native-route-session',
                    'body': body or '', 'policy_path': path.split('?')[0],
                })
        before = len(self.go.calls)
        for method, path, expected in (
            ('POST', '/api/gitforum/context', 405),
            ('GET', '/api/gitforum/posts', 405),
            ('GET', '/api/gitforum/posts/' + post + '/comments', 405),
            ('POST', '/api/gitforum/posts/' + post + '/like', 405),
            ('DELETE', '/api/gitforum/posts', 405),
            ('DELETE', '/api/gitforum/posts/' + post + '/status', 405),
            ('POST', '/api/gitforum/posts/' + post + '/status', 405),
            ('PUT', '/api/gitforum/posts/' + post, 405),
            ('GET', '/api/gitforum/posts/' + post, 405),
            ('OPTIONS', '/api/gitforum/posts/' + post, 418),
            ('OPTIONS', '/api/gitforum/posts/' + post + '/status', 418),
            ('OPTIONS', '/api/gitforum/posts', 418),
            ('OPTIONS', '/api/gitforum/posts/' + post + '/like', 418),
            ('OPTIONS', '/api/gitforum/posts/' + post + '/comments', 418),
            ('POST', '/api/gitforum/posts/' + post.upper() + '/comments', 404),
            ('POST', '/api/gitforum/posts/' + post + '/comments/unowned', 404),
            ('PUT', '/api/gitforum/posts/invalid/like', 404),
            ('DELETE', '/api/gitforum/posts/' + post.upper(), 404),
            ('DELETE', '/api/gitforum/posts/' + post + '/', 404),
            ('PUT', '/api/gitforum/posts/invalid/status', 404),
            ('PUT', '/api/gitforum/posts/' + post + '/status/unowned', 404),
            ('GET', '/api/gitforum/context/unowned', 404),
        ):
            with self.subTest(method=method, path=path):
                self.assertEqual(self.request(method, path)[0], expected)
        self.assertEqual(len(self.go.calls), before)


if __name__ == '__main__':
    unittest.main()
