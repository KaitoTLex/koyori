import fcntl, os, sys, subprocess, tempfile, select, time, termios
with tempfile.TemporaryDirectory() as root:
    master,slave=os.openpty()
    def child():
        os.setsid();fcntl.ioctl(0,termios.TIOCSCTTY,0)
    p=subprocess.Popen([os.path.abspath(sys.argv[1]),'keys'],env=dict(HOME=root,TERM='xterm',NVIM='fixture'),cwd=root,stdin=slave,stdout=slave,stderr=slave,preexec_fn=child)
    out=bytearray()
    def expect(needle):
        end=time.monotonic()+2
        while time.monotonic()<end:
            if select.select([master],[],[],.1)[0]:out.extend(os.read(master,4096))
            if needle in out:return
            assert p.poll() is None,out
        raise AssertionError(out)
    try:
        expect(b'Ctrl-L');os.write(master,b'i');expect(b'compose')
        os.write(master,b'\x1b[200~hidden\x1b[201~');expect(b'paste');assert b'hidden' not in out
        os.write(master,b'\x03');assert p.wait(timeout=3)==0
        print('PASS interactive keys')
    finally:
        if p.poll() is None:p.terminate();p.wait(timeout=3)
