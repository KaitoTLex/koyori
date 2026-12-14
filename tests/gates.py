"""No real CLI, commands or project metadata. Run with python3 -B."""
from organize import launch, Path, sys, tempfile


def exercise(h, width):
    cfg=h/'CONFIG_HOME/koyori'
    cfg.mkdir(parents=True)
    (cfg/'gates.toml').write_text(f'''[projects."{h}/demo"]
plan_first=true
durable_drafts=true
watch=["src/**"]
notify=["docs/*.md"]
max_lines=1
max_files=1
tokens=10
seconds=2
''')
    cli=h/'claude'
    cli.write_text(f'''#!{sys.executable}
import json,time,pathlib
prompt=json.loads(input())['message']['content']
with open('calls','a') as f: print(prompt,file=f)
def send(**v):print(json.dumps(v),flush=True)
send(type='system',subtype='init',session_id='sid',permissionMode='manual')
def tool(name,id,**data):send(type='assistant',message=dict(content=[dict(type='tool_use',name=name,id=id,input=data)]))
if prompt=='plan':
    tool('koyori_decision','d',choice='New schema',reason='Preserve history')
    tool('TodoWrite','p',todos=[dict(content='Migrate',status='pending')])
    data=dict(file_path='src/foo.rs',content='one\\ntwo')
    send(type='control_request',request_id='req',request=dict(subtype='can_use_tool',tool_name='Write',input=data))
    assert json.loads(input())==dict(type='control_response',response=dict(subtype='success',request_id='req',response=dict(behavior='allow',updatedInput=data)))
if prompt=='detect':
    tool('Bash','g',command='git push origin demo')
    send(type='user',message=dict(content=[dict(type='tool_result',tool_use_id='g',is_error=False)]))
    time.sleep(8)
if prompt=='clock':time.sleep(8)
if prompt=='notify':tool('Write','n',file_path='docs/a.md',content='line')
send(type='result',session_id='sid',subtype='success',usage=dict(input_tokens=10 if prompt=='tokens' else 0,output_tokens=0))
''')
    cli.chmod(0o700)
    with launch(h,width,claude=True) as w:
        w(text=b'detect-only');w(text=b'enforced')
        w(b'plan\r',plan=1,approvals=1,inbox=2)
        w(b'next\r',queued=1)
        assert not any(b'next' in p.read_bytes() for p in (h/'STATE_HOME/koyori').glob('state.db*'))
        w(b'\x18i',b'watch',mode='Inbox');w(b'\x1b',mode='Insert')
        w(b'\x18r',b'watch',mode='Review');w(text=b'size')
        w(b'Ay',mode='Review',approvals=1)
        w(b'\x1b',mode='Insert');w(b'\x18i\r',b'Migrate',mode='Detail')
        w(b'A',b'Confirm');w(b'y',mode='Inbox',approvals=1)
        w(b'\x1b',mode='Insert');w(b'\x18r',mode='Review');w(b'A',mode='Decision');w(b'y',last='completed',queued=1,turns=1)
        w(b'\x18ad\r',b'Preserve',mode='Detail');w(b'!',b'Veto',mode='Insert',turns=1)
        w(b'\x1b',mode='Normal')
    print(width,'plan, watch, size, local allow once, held queue, decision veto OK')
    for prompt,evidence in [('detect',b'push'),('tokens',b'tokens'),('clock',b'seconds')]:
        with launch(h,width,session=prompt,claude=True) as w:
            w(prompt.encode()+b'\r',last='interrupted')
            w(b'blocked\r',b'Gate',turns=1,draft_bytes=7)
            w(b'\x1b',mode='Normal')
        with launch(h,width,session=prompt,claude=True) as w:
            w(turns=1,draft_bytes=7,running=False,queued=0)
            w(b'\r',b'Gate',turns=1,draft_bytes=7)
            w(b'\x18i\r',evidence,mode='Detail');w(b'X',b'Confirm');w(b'y',mode='Inbox')
            w(b'\x1b',mode='Insert');w(b'\x1b',mode='Normal')
        print(width,prompt,'interrupted, evidence, send blocked, local decline OK')
    assert (h/'demo/calls').read_text().splitlines()==['plan','detect','tokens','clock']
    (h/'other').mkdir()
    (h/'other/gates.toml').write_text('not toml')
    with launch(h,width,project='other',claude=True) as w:
        w(b'tokens\r',last='completed',turns=1,inbox=1)
        w(b'\x1b',mode='Normal')
    print(width,'project isolation OK')

for width in (45,160):
    with tempfile.TemporaryDirectory() as tmp:exercise(Path(tmp),width)
