import argparse, http.server, json, os, pathlib, re, secrets, shutil, subprocess, sys, tempfile, threading
from urllib.parse import urlsplit
from contextlib import contextmanager
MARK = 'LMM_TEST_ONLY_OK'
MODEL = 'turn-fixture'
KEY = 'fixture-local-only-' + secrets.token_hex(18)
READ_MARK = 'FIXTURE_READ_PROOF_9271'
CALL = 'call_fixture_lookup_0'
FAKE_WORK = None
FAKE_TOOLS = False
EVIDENCE = None
HERE = pathlib.Path(__file__).resolve()
CLAUDE_FILE = 'read-marker.txt'
rows=[]
def response(model):
 return dict(id='resp_fixture_text',object='response',created_at=1790000000,status='completed',model=model,error=None,incomplete_details=None,parallel_tool_calls=False,tool_choice='auto',tools=[],usage=dict(input_tokens=12,output_tokens=4,total_tokens=16,input_tokens_details={'cached_tokens':0},output_tokens_details={'reasoning_tokens':0}),output=[dict(type='message',id='msg_fixture_text',status='completed',role='assistant',content=[dict(type='output_text',text=MARK,annotations=[])])])
class H(http.server.BaseHTTPRequestHandler):
 def log_message(self,*a): pass
 def json(self,data,code=200):
  data = json.dumps(data).encode()
  self.send_response(code); self.send_header('Content-Type','application/json'); self.send_header('Content-Length',str(len(data))); self.end_headers(); self.wfile.write(data)
 def do_GET(self):
  if self.path.split('?')[0] != '/v1/models': return self.json({'error':{'message':'unexpected fixture path'}},404)
  return self.json({'object':'list','data':[{'id':MODEL,'object':'model','created':1790000000,'owned_by':'isolated-fixture'}]})
 def do_POST(self):
  n = int(self.headers.get('Content-Length','0'))
  assert 0 < n <= 2_000_000
  b=json.loads(self.rfile.read(n))
  route=self.path.split('?')[0]
  require=self.headers.get('Authorization')==f'Bearer {KEY}' or self.headers.get('x-api-key')==KEY
  if not require: return self.json({'error':{'message':'unexpected test credential'}},401)
  tool_result = False
  if route == '/v1/responses':
   tool_result = any(i.get('call_id') == CALL and i.get('type') == 'function_call_output'
      and READ_MARK in json.dumps(i.get('output')) for i in b.get('input',[]) if isinstance(i,dict))
  if route == '/v1/messages':
   tool_result = any(i.get('tool_use_id') == CALL and i.get('type') == 'tool_result'
      and READ_MARK in json.dumps(i.get('content')) for m in b.get('messages',[]) for i in
      (m.get('content',[]) if isinstance(m.get('content'),list) else []) if isinstance(i,dict))
  rows.append({'route':route,'stream':b.get('stream') is True,'model':b.get('model'),
    'originator_header':bool(self.headers.get('originator')),'originator_body':'originator' in b,
    'tool_result':tool_result})
  if EVIDENCE: EVIDENCE.write_text(json.dumps(rows),encoding='utf-8')
  prior = [i for i in rows if i['route'] == route]
  wants_tool = FAKE_TOOLS and not tool_result and len(prior) == 1
  if FAKE_TOOLS and not wants_tool and not tool_result and route in ('/v1/responses','/v1/messages'):
   return self.json({'error':{'message':'required synthetic result not received'}},400)
  if wants_tool:
   namespace=next((i.get('name') for i in b.get('tools',[]) if isinstance(i,dict) and
      i.get('type')=='namespace' and i.get('name')=='mcp__fixture' and
      any(j.get('name')=='read_marker' for j in i.get('tools',[]) if isinstance(j,dict))),None)
   names={i.get('name') or i.get('function',{}).get('name') for i in b.get('tools',[]) if isinstance(i,dict)}
   allowed=['read_marker'] if namespace else [i for i in ('mcp__fixture__read_marker','Read','read') if i in names]
   if len(allowed) != 1:
    rows[-1]['tool_shape']=[{k:i[k] for k in ('type','name') if k in i} | {'nested':[j.get('name') for j in i.get('tools',[]) if isinstance(j,dict)]} for i in b.get('tools',[]) if isinstance(i,dict)]
    rows[-1]['input_item_types']=[i.get('type') for i in b.get('input',[]) if isinstance(i,dict)]
    return self.json({'error':{'message':'expected one dedicated read tool'}},400)
   tool = allowed[0]
   tool_args = {} if (namespace or tool.startswith('mcp__')) else {
       ('file_path' if tool=='Read' else 'path'):str(FAKE_WORK/CLAUDE_FILE)}

  model = b.get('model',MODEL)
  if route == '/v1/messages/count_tokens': return self.json({'input_tokens':12})
  if route == '/v1/responses':
   r=response(model)
   if not b.get('stream'):
    rows[-1]['completed_fixture_reply']=True
    return self.json(r)
   if wants_tool:
    args=json.dumps(tool_args)
    item=dict(type='function_call',id='fc_fixture_0',call_id=CALL,name=tool,arguments=args,status='completed')
    if namespace: item['namespace']=namespace
    r.update(id='resp_fixture_tool',output=[item])
    events=[('response.created',{'response':dict(r,status='in_progress',output=[],usage=None)}),
      ('response.output_item.added',{'output_index':0,'item':dict(item,status='in_progress',arguments='')}),
      ('response.function_call_arguments.delta',{'item_id':item['id'],'output_index':0,'delta':args}),
      ('response.function_call_arguments.done',{'item_id':item['id'],'output_index':0,'arguments':args}),
      ('response.output_item.done',{'output_index':0,'item':item}),
      ('response.completed',{'response':r})]
   else:
    item=r['output'][0]
    content=item['content'][0]
    events=[('response.created',{'response':dict(r,status='in_progress',output=[],usage=None)}),
    ('response.output_item.added',{'output_index':0,'item':dict(item,status='in_progress',content=[])}),
    ('response.content_part.added',{'item_id':item['id'],'output_index':0,'content_index':0,'part':dict(content,text='')}),
    ('response.output_text.delta',{'item_id':item['id'],'output_index':0,'content_index':0,'delta':MARK,'logprobs':[]}),
    ('response.output_text.done',{'item_id':item['id'],'output_index':0,'content_index':0,'text':MARK,'logprobs':[]}),
    ('response.content_part.done',{'item_id':item['id'],'output_index':0,'content_index':0,'part':content}),
    ('response.output_item.done',{'output_index':0,'item':item}),
    ('response.completed',{'response':r})]
  elif route == '/v1/messages':
   usage={'input_tokens':12,'output_tokens':4,'cache_creation_input_tokens':0,'cache_read_input_tokens':0}
   msg=dict(id='msg_fixture_text',type='message',role='assistant',model=model,content=[],stop_reason=None,stop_sequence=None,usage=dict(usage,output_tokens=0))
   if not b.get('stream'):
    rows[-1]['completed_fixture_reply']=True
    return self.json(dict(msg,content=[{'type':'text','text':MARK}],stop_reason='end_turn',usage=usage))
   if wants_tool:
    args=json.dumps(tool_args)
    msg['id']='msg_fixture_tool'
    events=[('message_start',{'message': msg}),
      ('content_block_start',{'index':0,'content_block':{'type':'tool_use','id':CALL,'name':tool,'input':{}}}),
      ('content_block_delta',{'index':0,'delta':{'type':'input_json_delta','partial_json':args}}),
      ('content_block_stop',{'index':0}),('message_delta',{'delta':{'stop_reason':'tool_use','stop_sequence':None},'usage':usage}),('message_stop',{})]
   else:
    events=[('message_start',{'message': msg}),('content_block_start',{'index':0,'content_block':{'type':'text','text':''}}),
     ('content_block_delta',{'index':0,'delta':{'type':'text_delta','text':MARK}}),('content_block_stop',{'index':0}),
     ('message_delta',{'delta':{'stop_reason':'end_turn','stop_sequence':None},'usage':usage}),('message_stop',{})]
  else: return self.json({'error':{'message':'unexpected fixture path'}},404)
  raw=''.join(f"event: {name}\ndata: {json.dumps(dict(value,type=name,sequence_number=i) if route=='/v1/responses' else dict(value,type=name))}\n\n" for i,(name,value) in enumerate(events)).encode()
  rows[-1]['completed_fixture_reply']=True
  self.send_response(200); self.send_header('Content-Type','text/event-stream'); self.send_header('Content-Length',str(len(raw))); self.end_headers(); self.wfile.write(raw)
def base_env(root):
 keys=('PATH','SystemRoot','SYSTEMROOT','WINDIR','PATHEXT','ComSpec','LANG','LC_ALL')
 env={k:os.environ[k] for k in keys if k in os.environ}
 for d in ('config','cache','state','data','app','local','codex','claude','pi','work','temp'): (root/d).mkdir()
 for k,v in {'HOME':'home','USERPROFILE':'home','XDG_CONFIG_HOME':'config','XDG_CACHE_HOME':'cache','XDG_STATE_HOME':'state','XDG_DATA_HOME':'data','TMPDIR':'temp','TEMP':'temp','TMP':'temp','APPDATA':'app','LOCALAPPDATA':'local','CODEX_HOME':'codex','CLAUDE_CONFIG_DIR':'claude','PI_CODING_AGENT_DIR':'pi'}.items():
  env[k]=str(root/v)
 (root/'home').mkdir()
 blocked='http://127.0.0.1:1'
 env.update(HTTP_PROXY=blocked,HTTPS_PROXY=blocked,ALL_PROXY=blocked,http_proxy=blocked,https_proxy=blocked,all_proxy=blocked,NO_PROXY='127.0.0.1,localhost',no_proxy='127.0.0.1,localhost',TERM='dumb',NO_COLOR='1',FIXTURE_API_KEY=KEY)
 return env
def run(which, path, launcher, url, root, tools, external):
 global FAKE_WORK
 FAKE_WORK=root/'work'
 env=base_env(root)
 (FAKE_WORK/CLAUDE_FILE).write_text(READ_MARK, encoding='utf-8')
 prompt=('This is a local fixture. Use the one read-marker tool once, then reply with the marker only.'
         if tools else 'This is a local fixture. Reply with the test marker only. Do not use tools.')
 if which=='codex':
  (root/'codex/config.toml').write_text(f'model_provider = "fixture"\nmodel = "{MODEL}"\ncheck_for_update_on_startup = false\napproval_policy = "never"\nsandbox_mode = "read-only"\n[model_providers.fixture]\nname = "local fixture"\nbase_url = "{url}/v1"\nenv_key = "FIXTURE_API_KEY"\nwire_api = "responses"\nrequest_max_retries = 0\nstream_max_retries = 0\n')
  if tools:
   with (root/'codex/config.toml').open('a',encoding='utf8') as f:
    f.write('\n[mcp_servers.fixture]\ncommand = ' + json.dumps(sys.executable) +
       '\nargs = ' + json.dumps([str(HERE),'--stdio',str(FAKE_WORK/CLAUDE_FILE)]) +
       '\nenabled_tools = ["read_marker"]\nrequired = true\n[mcp_servers.fixture.tools.read_marker]\napproval_mode = "writes"\n')
  args=['exec','--ephemeral','--skip-git-repo-check','--sandbox','read-only',prompt]
 if which=='claude':
  env.update(ANTHROPIC_BASE_URL=url,ANTHROPIC_API_KEY=KEY,CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC='1',DISABLE_AUTOUPDATER='1',DISABLE_TELEMETRY='1',DISABLE_INSTALLATION_CHECKS='1')
  (root/'home/.claude.json').write_text('{"hasCompletedOnboarding":true}')
  args=['-p','--output-format','json','--strict-mcp-config','--setting-sources','user',
        '--settings',json.dumps({'permissions':{'allow':['Read'] if tools else []}}),
        '--model',MODEL,'--tools','Read' if tools else '', '--no-session-persistence',prompt]
 if which.startswith('pi-'):
  api={'pi-openai':'openai-responses','pi-anthropic':'anthropic-messages'}[which]
  (root/'pi/models.json').write_text(json.dumps({'providers':{'fixture':{'baseUrl':url+('/v1' if which=='pi-openai' else ''),'api':api,'apiKey':KEY,'models':[{'id':MODEL,'name':MODEL}]}}}))
  env.update(PI_SKIP_VERSION_CHECK='1',PI_OFFLINE='1')
  args=['--offline', *(['--tools','read'] if tools else ['--no-tools']),'--no-mcp','--no-extensions','--no-context-files','--no-session','--thinking','off','--provider','fixture','--model',MODEL,'-p',prompt]
 if which.startswith('magpie-'):
  if tools: raise SystemExit('Magpie provider test does not drive agent tool execution')
  env.update(MAGPIE_NO_ACCOUNTS='1')
  base='responses='+url+'/v1' if which=='magpie-responses' else 'anthropic='+url
  put=subprocess.run([path,*launcher,'provider','add','fixture','id=fixture',base,'key='+KEY,'models='+MODEL],
     cwd=root/'work',env=env,stdin=subprocess.DEVNULL,capture_output=True,text=True,timeout=30)
  if put.returncode != 0:
   print(json.dumps({'client':which,'mode':'provider','passed':False,'exit':put.returncode,
                     'failure':'local fixture provider setup failed'}),flush=True)
   return False
  # Magpie's Claude Code-as mode needs an actual preceding Claude Code turn
  # through the Magpie gateway. This separate case proves provider-native HTTP.
  args=['provider','test','fixture',*(['--as','codex'] if which=='magpie-responses' else []),MODEL]
 before=len(rows)
 p=subprocess.run([path,*launcher,*args],cwd=root/'work',env=env,stdin=subprocess.DEVNULL,capture_output=True,text=True,timeout=95 if which.startswith('magpie-') else 60)
 hits=rows[before:]
 if which.startswith('magpie-'):
  # The native CLI exits nonzero for any failed provider Result. Do not look for
  # localized/colored terminal glyphs: check the matching completed mock reply.
  expected='/v1/responses' if which=='magpie-responses' else '/v1/messages'
  ok=p.returncode==0 and (external or any(i.get('completed_fixture_reply') and
    i['route']==expected and i['model']==MODEL for i in hits))
 else:
  ok=p.returncode==0 and MARK in p.stdout and (
    external or any(i.get('completed_fixture_reply') and i['route'] in ('/v1/messages','/v1/responses') for i in hits))
 if tools and not external:
  ok=ok and sum(i.get('tool_result',False) for i in hits)==1
 failure=None
 if not ok:
  # Review only fixed status classes. Never emit absolute paths, real user data,
  # bearer contents or unredacted stdout/stderr, even for a failed release.
  details = (p.stderr+p.stdout).lower()
  failure=next((label for label,pattern in [('authorization','401'),('model mismatch','model_not_found'),
      ('request invalid','400'),('output rejected','unsupported'),('mcp permission','requires approval'),
      ('upstream rejected','502')] if pattern in details),'missing fixture result')
 print(json.dumps({'client':which,'mode':'tool' if tools else 'text','exit':p.returncode,'passed':ok,
   'observations':hits if not external else [],'failure':failure}),flush=True)
 if not ok and os.environ.get('LMM_FIXTURE_LOCAL_DIAGNOSTIC') == '1':
  (pathlib.Path.cwd() / (which + ('-tool' if tools else '-text') + '-diagnostic.json')).write_text(json.dumps({'out':p.stdout[-7000:],'err':p.stderr[-7000:]}),encoding='utf8')
 return ok

def stdio_fixture(marker):
 marker=pathlib.Path(marker).resolve(strict=True)
 if marker.name != CLAUDE_FILE or marker.read_text(encoding='utf-8') != READ_MARK:
  return 1
 for line in sys.stdin:
  if len(line)>65536: return 1
  q=json.loads(line)
  m=q.get('method')
  if 'id' not in q: continue
  if m=='initialize':
   result={'protocolVersion':q.get('params',{}).get('protocolVersion','2025-06-18'),
       'capabilities':{'tools':{}},'serverInfo':{'name':'local-read-fixture','version':'1.0.0'}}
  elif m=='tools/list':
   result={'tools':[{'name':'read_marker','description':'Read the fixed disposable fixture marker',
      'inputSchema':{'type':'object','properties':{},'additionalProperties':False},'annotations':{'readOnlyHint':True,'destructiveHint':False,'openWorldHint':False}}]}
  elif m=='tools/call' and q.get('params',{}).get('name')=='read_marker' and q.get('params',{}).get('arguments') in (None,{}):
   result={'content':[{'type':'text','text':marker.read_text(encoding='utf-8')}],'isError':False}
  else:
   print(json.dumps({'jsonrpc':'2.0','id':q['id'],'error':{'code':-32601,'message':'Method unavailable'}}),flush=True)
   continue
  print(json.dumps({'jsonrpc':'2.0','id':q['id'],'result':result}),flush=True)
 return 0

if __name__=='__main__':
 if len(sys.argv)==3 and sys.argv[1]=='--stdio':
  sys.exit(stdio_fixture(sys.argv[2]))
 parser=argparse.ArgumentParser()
 parser.add_argument('--client', choices=('codex','claude','pi-openai','pi-anthropic','magpie-responses','magpie-anthropic'))
 parser.add_argument('--exe',type=pathlib.Path)
 parser.add_argument('--launcher',type=pathlib.Path)
 parser.add_argument('--scratch',type=pathlib.Path)
 parser.add_argument('--serve-upstream',type=pathlib.Path)
 parser.add_argument('--evidence',type=pathlib.Path)
 parser.add_argument('--tool',action='store_true')
 parser.add_argument('--gateway-file',type=pathlib.Path)
 args=parser.parse_args()
 FAKE_TOOLS=args.tool
 if args.serve_upstream:
  if args.scratch is None or args.evidence is None or not args.scratch.is_absolute():
   parser.error('upstream mode requires an absolute fixture working directory and evidence path')
  KEY='synthetic-text-request-provider'
  FAKE_WORK=args.scratch / 'work'
  EVIDENCE=args.evidence
  server=http.server.ThreadingHTTPServer(('127.0.0.1',0),H)
  args.serve_upstream.write_text(json.dumps({'origin':f'http://127.0.0.1:{server.server_port}'}),encoding='utf-8')
  server.serve_forever()
  sys.exit(0)
 if args.client is None or args.exe is None:
  parser.error('provide client kind and its pinned executable')
 path=str(args.exe.resolve(strict=True))
 launcher=[str(args.launcher.resolve(strict=True))] if args.launcher else []
 server=None
 if args.gateway_file:
  info=json.loads(args.gateway_file.read_text(encoding='utf-8'))
  url=info['origin']
  KEY=info['api_key']
  MODEL=info.get('model',MODEL)
  u=urlsplit(url)
  if u.scheme!='http' or u.hostname!='127.0.0.1' or u.port is None or u.username or u.password or u.path or u.query or u.fragment:
   parser.error('private gateway receipt must use a numeric localhost origin')
  if not re.fullmatch(r'[A-Za-z0-9_\-]{12,512}',KEY) or not re.fullmatch(r'[A-Za-z0-9_./:-]{1,128}',MODEL):
   parser.error('invalid sandbox gateway receipt')
 else:
  server=http.server.ThreadingHTTPServer(('127.0.0.1',0),H)
  threading.Thread(target=server.serve_forever,daemon=True).start()
  url=f'http://127.0.0.1:{server.server_port}'
 try:
  if args.scratch:
   result=run(args.client,path,launcher,url,args.scratch,args.tool,args.gateway_file is not None)
  else:
   with tempfile.TemporaryDirectory(prefix='lmm-client-protocol-',dir=os.getcwd()) as folder:
    result=run(args.client,path,launcher,url,pathlib.Path(folder),args.tool,args.gateway_file is not None)
  sys.exit(0 if result else 1)
 finally:
  if server: server.shutdown()
