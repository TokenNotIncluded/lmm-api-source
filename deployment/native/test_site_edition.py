#!/usr/bin/env python3
"""Verify that the native ingress selects a document and protects Extensions."""
import http.client
from contextlib import closing
import http.server
import pathlib
import shutil
import socket
import subprocess
import tempfile
import threading
import time
import unittest

TEMPLATES = pathlib.Path(__file__).resolve().parent / 'templates'


class Core(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        country = self.headers.get('X-Test-Peer-Country')
        restricted = self.server.restricted and country == 'CN'
        if self.path == '/api/site/edition':
            self.send_response(200)
            self.send_header('X-LMM-Site-Edition', 'ssmcp' if restricted else 'full')
        elif self.path == '/api/site/edition/full-access':
            self.send_response(403 if restricted else 204)
            if restricted:
                self.send_header('X-LMM-Site-Edition', 'ssmcp')
        else:
            self.send_response(404)
        self.end_headers()

    def log_message(self, *_):
        pass


@unittest.skipUnless(shutil.which('nginx'), 'local nginx is required')
class NativeSiteEdition(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix='lmm-site-edition-')
        self.addCleanup(directory.cleanup)
        root = pathlib.Path(directory.name)
        (root / 'ssmcp-assets').mkdir()
        (root / 'index.html').write_text('Full site')
        (root / 'ssmcp-assets/index.html').write_text('SSMCP site')
        (root / 'ssmcp-assets/relay.js').write_text('Relay bundle')
        (root / 'products').write_text('Extensions payload')
        self.core = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Core)
        self.core.restricted = True
        threading.Thread(target=self.core.serve_forever, daemon=True).start()
        self.addCleanup(self.core.server_close)
        self.addCleanup(self.core.shutdown)
        with socket.socket() as listener:
            listener.bind(('127.0.0.1', 0))
            self.port = listener.getsockname()[1]

        upstream = root / 'upstream.conf'
        upstream.write_text(
            f'proxy_pass http://127.0.0.1:{self.core.server_port};\n'
            'proxy_set_header X-Test-Peer-Country $test_peer_country;\n'
        )
        (root / 'site-edition-locations.conf').write_text(
            (TEMPLATES / 'site-edition-locations.conf').read_text().replace(
                '/etc/nginx/lmm/site-edition-core-upstream.conf', str(upstream)
            )
        )
        config = root / 'nginx.conf'
        config.write_text(f'''
            daemon off;
            master_process off;
            error_log stderr;
            pid {root}/nginx.pid;
            events {{ worker_connections 64; }}
            http {{
                access_log off;
                client_body_temp_path {root}/client-body;
                proxy_temp_path {root}/proxy;
                fastcgi_temp_path {root}/fastcgi;
                uwsgi_temp_path {root}/uwsgi;
                scgi_temp_path {root}/scgi;
                include {TEMPLATES}/site-edition-http.conf;
                map $http_x_test_connection $test_peer_country {{
                    mainland CN;
                    outside JP;
                    default "";
                }}
                server {{
                    listen 127.0.0.1:{self.port};
                    root {root};
                    include {root}/site-edition-locations.conf;
                    location = /products {{
                        include {TEMPLATES}/site-edition-extensions.conf;
                    }}
                    location = /index.html {{
                        include {TEMPLATES}/site-edition-spa.conf;
                    }}
                    location / {{
                        try_files $uri @spa;
                    }}
                    location @spa {{
                        include {TEMPLATES}/site-edition-spa.conf;
                    }}
                }}
            }}
        ''')
        args = [shutil.which('nginx'), '-p', str(root), '-c', str(config)]
        subprocess.run([*args, '-t'], check=True, capture_output=True)
        process = subprocess.Popen(args, stderr=subprocess.PIPE)

        def stop():
            process.terminate()
            process.communicate(timeout=5)

        self.addCleanup(stop)
        for _ in range(50):
            try:
                self.request('/')
                break
            except OSError:
                time.sleep(0.02)
        else:
            self.fail('Nginx did not start')

    def request(self, path, connection='mainland'):
        with closing(http.client.HTTPConnection('127.0.0.1', self.port, timeout=5)) as client:
            client.request('GET', path, headers={
                'X-Test-Connection': connection,
                'X-Test-Peer-Country': 'JP',
            })
            response = client.getresponse()
            return response.status, response.getheader('Cache-Control'), response.read()

    def test_home_and_deep_links_use_the_same_edition(self):
        for path in ('/', '/index.html', '/sign-in', '/sign-up', '/wallet', '/ssmcp-preview'):
            with self.subTest(path=path):
                self.assertEqual(self.request(path), (200, 'private, no-store', b'SSMCP site'))
                self.assertEqual(
                    self.request(path, 'outside'),
                    (200, 'private, no-store', b'Full site'),
                )
        self.assertEqual(self.request('/ssmcp-assets/relay.js')[2], b'Relay bundle')
        self.assertEqual(self.request('/ssmcp-assets/index.html')[0], 404)
        self.assertEqual(self.request('/__lmm_site_full_access')[0], 404)

    def test_only_full_edition_can_access_extensions(self):
        status, _, body = self.request('/products')
        self.assertEqual(status, 403)
        self.assertIn(b'WEB_EDITION_FEATURE_UNAVAILABLE', body)
        self.assertEqual(self.request('/products', 'outside')[2], b'Extensions payload')
        self.assertEqual(self.request('/products', 'unknown')[2], b'Extensions payload')
        self.core.restricted = False
        self.assertEqual(self.request('/products')[2], b'Extensions payload')
        self.assertEqual(self.request('/')[2], b'Full site')


if __name__ == '__main__':
    unittest.main()
