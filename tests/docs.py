"""Literal PTY checks, no model or installed provider. Docs is a lane:
ctrl+x d (or tab) switches to it; reading keys work after esc."""
from organize import launch, Path, tempfile


def evidence(home, width):
    root = home/'demo'
    root.mkdir()
    (root/'lib.rs').write_text('mod parser;\nfn parse() {}\n')
    with launch(home,width) as w:
        w(b'lib.rs:2 parser\r', running=True)
        w(b'work\x18d', b'evidence only', lane='docs', mode='Insert', docs_count=0, draft_bytes=4, running=True)
        w(b'\x1b', mode='Normal')
        w(b'2',b'Reported:',docs_count=1,running=False)
        w(b'e',b'parse()', lane='docs')
        w(b'\x1b',mode='Normal')
        w(b'3z',b'declares',docs_count=1)
        w(b'i\x15why?\r', b'disabled',turns=1,queued=0,draft_bytes=4)
        w(b'\x18d',lane='build',mode='Insert',draft_bytes=4)
        w(b'\x1b',mode='Normal')
    with launch(home,width,session='two') as w:
        w(b'\x18d',lane='docs');w(b'\x1b',mode='Normal')
        w(b'3',b'lib.rs:2',lane='docs',docs_count=1,turns=0)
        w(b'\x18d',lane='build')
    print(width,'Evidence, navigation, depth, drafts, project persistence OK')


def companion(home,width):
    cfg=home/'CONFIG_HOME/koyori/config.toml'
    cfg.parent.mkdir(parents=True,mode=0o700)
    cfg.write_text('[docs]\nharness="fixture"\nroute="offline"\nmodel="extract"\neffort="low"\ntokens=10000\n')
    # Wide screens show docs in the side pane too, so they keep running beside the build.
    beside = width >= 150
    with launch(home,width) as w:
        w(b'first\r',last='completed',docs_active=beside)
        w(b'\x18d',lane='docs');w(b'\x1b',mode='Normal')
        s=w(b'2',b'Fixture',lane='docs',docs_active=True,docs_count=1)
        pid=s['docs_pid']
        assert s['docs_used']>0 and s['docs_updates']==1
        proc=Path(f'/proc/{pid}')
        assert set(p.name for p in (proc/'fd').iterdir())=={'0','1'}
        assert 'Seccomp:\t2' in (proc/'status').read_text()
        assert not (proc/'environ').read_bytes()
        w(b'\x1b[O',lane='docs',docs_active=False)
        assert not proc.exists()
        w(b'\x1b[I',lane='docs',docs_active=True,docs_updates=1)
        w(b'i\x18d',lane='build',mode='Insert',docs_active=beside)
        w(b'second\r',running=True,docs_count=1)
        w(b'\x18d',lane='docs',docs_count=1,docs_updates=1,running=True)
        w(docs_count=2,docs_updates=2,running=False)
        w(b'why?\r', b'Q: why?',turns=2,queued=0,docs_updates=2)
        w(b'\x1b',mode='Normal');w(b't',b'todo?',todos=0)
        used=w(b'y',todos=1,turns=2)['docs_used']
        w(b'i\x18d',lane='build',mode='Insert')
        w(b'\x1b',mode='Normal')
    cfg.write_text('[docs]\nharness="fixture"\ntokens=1\n')
    with launch(home,width) as w:
        w(b'\x18d',lane='docs',docs_count=2,docs_used=used,docs_updates=2)
        w(b'why\r',b'budget',turns=2,docs_used=used)
        w(b'\x18d',lane='build')
    print(width,'Seccomp probes, lifetime, catchup, Ask, promotion, persistent budget OK')


def fail_closed(home):
    import sqlite3
    cfg=home/'CONFIG_HOME/koyori/config.toml'
    cfg.parent.mkdir(parents=True,mode=0o700)
    cfg.write_text('[docs]\nharness="fixture"\ntokens=10000\n')
    with launch(home,45) as w:
        w(b'fail closed\r',last='completed')
        db=sqlite3.connect(home/'STATE_HOME/koyori/state.db')
        db.execute("CREATE TRIGGER broken BEFORE INSERT ON docs BEGIN SELECT raise(FAIL,'fixture fault'); END")
        db.commit()
        w(b'\x18d',lane='docs',docs_active=False)
        w(b'\x18d',lane='build'); w(b'\x1b',mode='Normal')
        db.execute('DROP TRIGGER broken'); db.commit(); db.close()
    with launch(home,45) as w:
        w(b'\x18d',lane='docs',docs_count=1,docs_active=False,docs_updates=0)
        w(b'\x18d',lane='build')
    print('Interrupted journal write freezes dispatch and recovers evidence OK')


with tempfile.TemporaryDirectory() as tmp:
    fail_closed(Path(tmp))

for width in (45,160):
    with tempfile.TemporaryDirectory() as tmp:
        companion(Path(tmp),width)
    with tempfile.TemporaryDirectory() as tmp:
        evidence(Path(tmp),width)
