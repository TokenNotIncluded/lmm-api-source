"""Verified official clients, local test calls only."""
import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
MAGPIE = '0.1.2512'
VERSIONS = {
 'codex': ('@openai/codex', 'codex', '0.178.0'),
 'claude': ('@anthropic-ai/claude-code', 'claude', '2.1.348'),
 'pi-openai': ('@earendil-works/pi-coding-agent', 'pi', '1.10.0'),
 'pi-anthropic': ('@earendil-works/pi-coding-agent', 'pi', '1.10.0'),
}
MAGPIE_SHA = {
 'linux-amd64':'c1d3334f2c4b358e0784d51905cca7fa59a83619ae65b0830e5d5ee0f3162b92',
 'linux-arm64':'d1f74173a5091dc6f7141b3e0714030c8b1dbd73d8b3084c799a8a36ed887dec',
 'darwin-amd64':'987db90bd4bda64bc034a20c4c2a251d1222a57c504206bb0f849da472141879',
 'darwin-arm64':'39bbcf804db662d21404b1df01fa78f4faaf761156b3298bc65cac9e6b227b8d',
 'windows-amd64.exe':'cff8a964ac47ac154c603f97914ae4472dc9c13c314b8be7d5a25956b5752941',
 'windows-arm64.exe':'b31d8baed5f5c8f7ddae6a070ce657966a52d0cd0533d4ad2cad3ff95802dea5',
}
def magpie(out):
 arch={'amd64':'amd64','x86_64':'amd64','aarch64':'arm64','arm64':'arm64'}[platform.machine().lower()]
 host={'win32':'windows','darwin':'darwin','linux':'linux'}[sys.platform]
 tag=f'{host}-{arch}'+('.exe' if host=='windows' else '')
 asset='magpie-cli-'+tag
 path=out/asset
 digest=hashlib.sha256()
 size=0
 with urllib.request.urlopen(f'https://github.com/yetone/magpie-releases/releases/download/v{MAGPIE}/{asset}',timeout=90) as r,path.open('xb') as f:
  for chunk in iter(lambda:r.read(1048576), b''):
   size+=len(chunk)
   if size>150_000_000: raise RuntimeError('official release artifact too large')
   digest.update(chunk);f.write(chunk)
 if digest.hexdigest()!=MAGPIE_SHA[tag]: raise RuntimeError('official Magpie release checksum mismatch')
 path.chmod(0o700)
 return path

def client(actor,magpie_exe):
 if actor.startswith('magpie-'): return magpie_exe, None, MAGPIE
 package,bin_name,version=VERSIONS[actor]
 root=HERE/'node_modules'/package
 p=json.loads((root/'package.json').read_text(encoding='utf-8'))
 if p['name']!=package or p['version']!=version: raise RuntimeError('native package identity mismatch')
 if actor=='claude':
  # Its official npm wrapper is populated only by postinstall. Read the
  # pinned platform dependency instead of executing installation scripts.
  arch={'amd64':'x64','x86_64':'x64','aarch64':'arm64','arm64':'arm64'}[platform.machine().lower()]
  native_pkg=package+'-'+sys.platform+'-'+arch
  if p.get('optionalDependencies',{}).get(native_pkg)!=version:
   raise RuntimeError('Claude native platform package is not pinned')
  native_root=(HERE/'node_modules'/native_pkg).resolve(strict=True)
  native=json.loads((native_root/'package.json').read_text(encoding='utf-8'))
  if native['name']!=native_pkg or native['version']!=version:
   raise RuntimeError('Claude native platform package identity mismatch')
  name='claude.exe' if sys.platform=='win32' else 'claude'
  choices=[f.resolve(strict=True) for f in (native_root/name,native_root/'bin'/name) if f.is_file()]
  if len(choices)!=1 or not choices[0].is_relative_to(native_root):
   raise RuntimeError('unrecognized Claude native package binary')
  return choices[0],None,version
 path=root/(p['bin'] if isinstance(p['bin'],str) else p['bin'][bin_name])
 path=path.resolve(strict=True)
 if not path.is_relative_to(root.resolve()) or path.suffix not in ('.js','.cjs','.mjs'):
  raise RuntimeError('unrecognized primary launcher')
 return Path(shutil.which('node')).resolve(strict=True), path, version

def main():
 bad=[]
 with tempfile.TemporaryDirectory(prefix='lmm-protocol-native-') as td:
  root=Path(td)
  magpie_exe=magpie(root)
  for actor in [*VERSIONS,'magpie-responses','magpie-anthropic']:
   for mode in ('text',) if actor.startswith('magpie-') else ('text','tool'):
    try:
     exe,entry,version=client(actor,magpie_exe)
     print(f'{sys.platform}/{platform.machine()} {actor} pinned {version} {mode}',flush=True)
     env={k:os.environ[k] for k in ('PATH','SystemRoot','WINDIR','PATHEXT','ComSpec') if k in os.environ}
     env.update(HOME=td,USERPROFILE=td,XDG_CONFIG_HOME=td,APPDATA=td,LOCALAPPDATA=td,DISABLE_AUTOUPDATER='1',PI_SKIP_VERSION_CHECK='1',MAGPIE_NO_ACCOUNTS='1')
     v=subprocess.run([str(exe),*([str(entry)] if entry else []),'--version'],env=env,cwd=td,
                      capture_output=True,text=True,encoding='utf-8',errors='replace',timeout=25)
     if v.returncode or not re.search(r'(?<![\d.])'+re.escape(version)+r'(?![\d.])',v.stdout+v.stderr):
      raise RuntimeError('reported native version mismatch')
     args=[sys.executable,str(HERE/'client_protocol_matrix.py'),'--client',actor,'--exe',str(exe)]
     if entry: args+=['--launcher',str(entry)]
     if mode=='tool': args+=['--tool']
     rc=subprocess.run(args,cwd=root,timeout=110).returncode
     if rc: bad.append(actor+':'+mode)
    except (RuntimeError,OSError,subprocess.TimeoutExpired): bad.append(actor+':'+mode)
 if bad: print('FAILED: '+', '.join(bad),file=sys.stderr)
 return bool(bad)

if __name__=='__main__': sys.exit(main())
