"""Private Work state; no model, Git or network."""
import sqlite3
from organize import launch, Path, tempfile

class Crash(Exception): pass

with tempfile.TemporaryDirectory() as d:
    h=Path(d)
    db=h/'STATE_HOME/koyori/state.db'
    cfg=h/'CONFIG_HOME/koyori/gates.toml'
    with launch(h,45) as w:
        w(b'never-on-disk',draft_bytes=13)
        assert not any(b'never-on-disk' in p.read_bytes() for p in db.parent.glob('state.db*'))
        w(b'\x1b',mode='Normal')
    cfg.parent.mkdir(exist_ok=True)
    cfg.write_text(f'[projects."{h}/demo"]\ndurable_drafts=true\n')
    text='日é\nxy'.encode()
    try:
        with launch(h,45) as w:
            w(text=b'Draft:disk',draft_bytes=0)
            w(b'\x1b[200~'+text+b'\x1b[201~\x1b[D',caret=len(text)-1,draft_bytes=len(text))
            assert all(p.stat().st_mode & 0o777 == 0o600 for p in db.parent.glob('state.db*'))
            raise Crash # launch finally kills the child
    except Crash: pass
    with launch(h,160) as w:
        w(caret=len(text)-1,draft_bytes=len(text),turns=0,mode='Insert')
        w(b'\x1b',mode='Normal')
        w(b'\x17v',tab=2,draft_bytes=0,mode='Normal')
        w(b'isecond',draft_bytes=6)
        w(b'\x1b',mode='Normal')
    for kw in [dict(session='other'),dict(project='other')]:
        with launch(h,45,**kw) as w: w(draft_bytes=0)
    with launch(h,160) as w:
        w(draft_bytes=len(text),turns=0)
        w(b'\x1b',mode='Normal')
        w(b'gt',tab=2,draft_bytes=6)
        w(b':discard\r',draft_bytes=0)
        w(b'gt',tab=1,draft_bytes=len(text))
        with sqlite3.connect(db) as conn:
            conn.execute("CREATE TRIGGER deny BEFORE DELETE ON work_drafts BEGIN SELECT RAISE(ABORT,'test denied'); END")
            w(b'i\r',b'denied',turns=0,draft_bytes=len(text))
            assert conn.execute('select body from work_drafts').fetchall()==[(text.decode(),)]
            conn.execute('DROP TRIGGER deny')
            w(b'\r',turns=1,draft_bytes=0,last='completed')
            assert conn.execute('select prompt from turns').fetchall()==[(text.decode(),)]
            assert not conn.execute('select * from work_drafts').fetchall()
        w(b'\x1b',mode='Normal')
    with launch(h,45) as w:
        w(turns=1,draft_bytes=0)
        w(b'\x1b',mode='Normal')
        w(b'gt',tab=2,draft_bytes=0)
    try:
        with launch(h,45) as w:
            w(b'end',caret=3)
            raise Crash
    except Crash: pass
    with launch(h,45) as w:
        w(caret=3,turns=1)
        w(b'!',caret=4,draft_bytes=4)
        w(b'\x1b',mode='Normal')
    cfg.unlink()
    with launch(h,45) as w:
        w(draft_bytes=0)
        w(b'off\r',turns=2,last='completed')
        w(b'\x1b',mode='Normal')
    cfg.write_text(f'[projects."{h}/demo"]\ndurable_drafts=true\n')
    with launch(h,45) as w: w(turns=2,draft_bytes=0)
    print('PASS default off, private WAL, kill, UTF-8 cursor, tabs, isolation, discard, transaction rollback, send')
