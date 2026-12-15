"""Only the fixture listens. No CLI credentials, no external endpoints."""
import http.server, json, os, pathlib, subprocess, sys, tempfile, threading, time

seen = []
key = 'SYNTHETIC_GATEWAY_CANARY'
class Fixture(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args): pass
    def do_GET(self):
        seen.append((self.path, self.headers.get('Authorization')))
        code = {'/redirect/health':302, '/bad/models':401, '/none/models':404}.get(self.path,200)
        if self.path == '/slow/health': time.sleep(.4)
        self.send_response(code)
        if code == 302: self.send_header('Location','/forbidden')
        self.end_headers()
        body = {'data':[{'id':'listed','context_length':8192},{'id':'manual','context_length':12},
            {'id':'~vendor/model-latest','context_length':0},{'id':'not a model'},{'context_length':5}], 'message':key}
        if self.path.startswith('/echo'): body['data'].append({'id':'leak-'+key})
        if self.path.startswith('/wrong'): body = {'error':key}
        try: self.wfile.write(json.dumps(body).encode())
        except BrokenPipeError: pass

with tempfile.TemporaryDirectory() as home, http.server.ThreadingHTTPServer(('127.0.0.1',0), Fixture) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    root = pathlib.Path(home)
    cfg = root/'config.toml'
    env = dict(HOME=home, KOYORI_CONFIG=str(cfg), TEST_FIXTURE_KEY=key, http_proxy='http://127.0.0.1:1')
    def run(name, options, cmd='doctor'):
        cfg.write_text(f'''[gateways.test]
kind='chat'
base='http://127.0.0.1:{server.server_port}/{name}'
{options}
[gateways.test.models.manual]
context=131072
''')
        result=subprocess.run([os.path.abspath(sys.argv[1]),cmd,'test'],cwd=root,env=env,capture_output=True,timeout=5)
        assert key.encode() not in result.stdout+result.stderr
        assert result.returncode==0, result.stderr
        return json.loads(result.stdout)['test']
    auth="key={env='TEST_FIXTURE_KEY'}\nlist_path='models'"
    ok=run('ok',auth+"\nhealth_path='health'")
    assert sorted(seen)==[('/ok/'+p,'Bearer '+key) for p in ['health','models']]
    assert ok['models']['listed']['context']==8192 and ok['models']['manual']['context']==131072
    # Unusable entries are skipped, not fatal; OpenRouter's ~ aliases are models.
    assert ok['catalog']['status']=='ok' and ok['models']['~vendor/model-latest']['context'] is None
    assert sorted(ok['models'])==['listed','manual','~vendor/model-latest'],ok['models']
    assert ok['catalog']['auth']=='unknown' and ok['health']['status']=='ok'
    print('fixture doctor:',json.dumps(ok))
    assert run('redirect',"health_path='health'")['health']['status']=='redirect'
    assert seen[-1]==('/redirect/health',None)
    assert run('bad',auth)['catalog']['auth']=='rejected'
    assert run('none',auth)['catalog']['status']=='missing'
    assert run('wrong',auth)['catalog']['status']=='invalid'
    assert run('echo',auth)['catalog']['status']=='invalid'
    assert run('slow',"health_path='health'\nprobe_ms=100")['health']['status']=='timeout'
    count=len(seen)
    assert run('off','')['catalog']['status']=='disabled'
    assert run('off',"key={env='MISSING'}\nlist_path='models'")['catalog']['status']=='key-unavailable'
    assert len(seen)==count and not list(root.glob('**/*.db'))
    first=run('ok',auth,'models')
    count=len(seen)
    cached=run('ok',auth,'models')
    assert len(seen)==count and first['models']==cached['models'] and cached['cache']=='fresh'
    files=list(root.glob('**/*.catalog'))
    assert files and all(f.stat().st_mode & 0o777 == 0o600 and key.encode() not in f.read_bytes() for f in files)
    assert run('bad',auth,'models')['catalog']['auth']=='rejected'
    for f in files: os.utime(f,(1,1))
    assert run('ok',auth,'models')['catalog']['status']=='ok'
    server.shutdown()
    print('fixture gateway PASS; GET only:',[p for p,_ in seen])
