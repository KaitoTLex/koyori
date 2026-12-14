"""Two live TUI sessions with separate controlling terminals and projects."""
from organize import launch, Path, tempfile

with tempfile.TemporaryDirectory() as tmp:
    home=Path(tmp)
    with launch(home,45) as a, launch(home,160,'wide','two') as b:
        for w,width in [(a,45),(b,160)]:
            w(b'\x1b[200~'+b'line\n'+b'\n'*80+b'end'+b'\x1b[201~\r',running=True)
            w(b'\x1b',mode='Normal')
            w(b'\x17s',tab=2,visible=1 if width==45 else 2)
        for w in [a,b]:
            w(notifications=1)
            w(b'\x17k',tab=1,last='completed')
            w(b'kkk',scroll=3)
            w(b'\x17j',tab=2,scroll=0)
            w(b'\x17=\x17k',tab=1,scroll=3)
            w(b'\x17c',tab=2,visible=1)
            w(b' n',tab=3,turns=0)
            w(b'gt',tab=1,scroll=3)
            w(b'gT',tab=3,scroll=0)
    print('PASS overlapping 45/160 controlling PTYs, horizontal splits, independent scroll, notifications and wrap')
