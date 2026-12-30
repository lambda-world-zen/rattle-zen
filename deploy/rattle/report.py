#!/usr/bin/env python3
"""report.py [loop]    Draws the Rattle build as it is now: live.html, once or every minute until it is published.

Every figure is read from the rented machine or from the watcher's log. If a reading fails, the page keeps the
last one and says how old it is. Run as root; the watcher (tools/rattle-build/job.py) is not touched."""
import html,json,re,sys,time
from pathlib import Path
RUN=Path('/mnt/data/zen-rattle/run2');sys.path.insert(0,str(RUN));sys.dont_write_bytecode=True;sys.argv=sys.argv[:1]+sys.argv[1:]
import job
HERE=Path(__file__).resolve().parent;SEEN=RUN/'readings.jsonl';BEGAN=1798532638;PRICE=.337   # 05:23:58 ART, 29 December
CSS=re.search(r'<style>(.*?)</style>',(HERE.parent/'plans/backoffice/screen.html').read_text(),re.S)[1]
ASK='''cd /workspace; echo "exit=$(cat exitcode 2>/dev/null)"; echo "stage=$(grep -oE '^Stage [0-9]' build.log | tail -1 | cut -c7-)"
w=src/rattle/build/stage1/bootstrap.work; echo "all=$(grep -oE '^MIR: [0-9]+' build.log | cut -c6-)"; echo "done=$(ls $w 2>/dev/null | grep -cE '^Mir[0-9]+$')"
echo "names=$(grep -c '^names: ' build.log)"; echo "cores=$(nproc)"; echo "load=$(cut -d' ' -f1 /proc/loadavg)"
echo "arm_exit=$(cat arm64.exit 2>/dev/null)"; echo "arm=$(grep -oE '^(Stage [0-9]|Compiler for .*)' arm64.log 2>/dev/null | tail -1)"'''
clock=lambda t:time.strftime('%H:%M',time.gmtime(t-10800))


def read():
    try:
        answer=job.ssh(ASK).stdout.decode();now=dict(l.split('=',1) for l in answer.splitlines() if '=' in l)
        if 'stage' not in now:return
        now['at']=int(time.time())
        with open(SEEN,'a') as f:f.write(json.dumps(now)+'\n')
    except Exception as error:print('no reading:',type(error).__name__,flush=True)


def draw():
    seen=[json.loads(l) for l in SEEN.read_text().splitlines()] if SEEN.exists() else []
    if not seen:return False
    now=seen[-1];log=(RUN/'progress').read_text();num=lambda r,k:int(r.get(k) or 0)
    stage=num(now,'stage');arm='arm64 compilers started' in log;armed='arm64 compilers finished' in log;saved='compiler finished' in log;gone='destroying' in log
    published=(RUN/'published').exists();tested=(RUN/'tested').exists()
    made=[('Proof checker','Built with Rust',0),('First compiler','Slow, made by the proof checker',1),('Whole compiler','Made by the first one',2),('Faster build of it','Made by itself',3),('Full speed','Made by itself',4),('The same again','Must match byte for byte',5)]
    steps=[(t,n,'done' if saved or stage>i else 'now' if stage==i else 'next') for t,n,i in made]
    steps+=[('Zen test program','Rattle beside Rust','done' if tested else 'now' if saved else 'next'),('arm64 compilers','Linux and Mac','done' if armed else 'now' if arm else 'next'),('Published','Hugging Face, with notes','done' if published else 'now' if armed else 'next')]
    all_,done=num(now,'all'),num(now,'done');fresh=int(time.time())-now['at'];first=stage==1 and not saved and all_
    same=[r for r in seen if num(r,'stage')==1 and num(r,'done')];rate=0
    if first:
        back=[r for r in same if r['at']>=now['at']-1800]
        if len(back)>1 and back[-1]['at']-back[0]['at']>=240:rate=(num(back[-1],'done')-num(back[0],'done'))/((back[-1]['at']-back[0]['at'])/60)
    left=(all_-done)/rate if rate>0 else None
    metric=lambda v,l:f'<div class="metric"><b>{v}</b><span>{l}</span></div>'
    ran=(now['at']-BEGAN)/3600;hours=f'{int(ran)} h {int(ran%1*60):02d}'
    cards=metric(f"{sum(s[2]=='done' for s in steps)} of {len(steps)}",'steps finished')+metric(hours,'since the build began')+metric(f'${ran*PRICE:.2f}','spent on the machine')+metric(f"{float(now.get('load') or 0):.0f} of {now.get('cores')}",'processor threads busy')
    chart=''
    if len(same)>2:
        t0,t1=same[0]['at'],max(same[-1]['at'],same[0]['at']+60);top=max(all_,1);pts=' '.join(f"{(r['at']-t0)/(t1-t0)*600:.1f},{120-num(r,'done')/top*112:.1f}" for r in same)
        chart=f'<svg viewBox="0 0 600 130" role="img" aria-label="Parts translated over time"><line x1="0" y1="8" x2="600" y2="8" class="goal"/><polyline points="{pts}"/></svg><div class="axis"><span>{clock(t0)}</span><span>line on top: all {all_:,}</span><span>{clock(t1)}</span></div>'
    big=''
    if first:
        when=f'At the pace of the last half hour this step ends about <b>{clock(now["at"]+left*60)}</b>.' if left else 'The pace is not known yet; it needs a few readings.'
        big=f'<section class="card"><h2>Now: translating the first compiler</h2><div class="big"><b>{done:,}</b><span>of {all_:,} parts</span><em>{done/all_*100:.0f}%</em></div><div class="bar2"><i style="width:{done/all_*100:.1f}%"></i></div>{chart}<p class="note">{f"{rate:.0f} parts a minute. " if rate else ""}{when} Parts differ in size, so this can move.</p></section>'
    elif arm and not armed:big=f'<section class="card"><h2>Now: the arm64 compilers</h2><p>{html.escape(now.get("arm") or "starting")}</p></section>'
    label='Being updated, last reading '+clock(now['at']) if fresh<240 and not published else 'Finished' if published else 'Machine given back, last reading '+clock(now['at']) if gone else f'No reading for {fresh//60} min'
    mark={'done':'✓','now':'●','next':''};flow=''.join(f'<li class="{s}"><i>{mark[s]}</i><div><b>{t}</b><span>{n}</span></div></li>' for t,n,s in steps)
    told=[];names={f'Stage {i}':t+' begins' for t,_,i in made}
    for l in log.splitlines():
        text=' '.join(l[9:].split());text=names.get(text,text)
        if 'Filesystem' in text or any(text==t for _,t in told):continue   # the start-up check, and repeats after the watcher restarts
        told.append((l[:5],text))
    events=''.join(f'<div class="line"><span>{html.escape(t)}</span><b class="no">{at}</b></div>' for at,t in told[-8:][::-1])
    out=f'''<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="refresh" content="30"><title>Rattle build</title><style>{CSS}
.shell{{max-width:820px}}.card{{margin-bottom:10px}}.big{{display:flex;align-items:baseline;gap:10px;flex-wrap:wrap}}.big b{{font-size:44px;line-height:1;color:var(--num)}}.big em{{margin-left:auto;font-style:normal;font-weight:700;font-size:22px;color:var(--num)}}
.bar2{{height:12px;border-radius:6px;background:var(--hair);overflow:hidden;margin:12px 0}}.bar2 i{{display:block;height:100%;background:var(--accent)}}svg{{width:100%;height:auto;display:block;margin-top:14px}}polyline{{fill:none;stroke:var(--accent);stroke-width:3;stroke-linejoin:round}}.goal{{stroke:var(--line);stroke-dasharray:4 5}}.axis{{display:flex;justify-content:space-between;color:var(--label);font-size:12px}}
ol{{list-style:none;margin:0;padding:0;display:grid;grid-template-columns:repeat(3,1fr);gap:8px}}li{{display:flex;gap:10px;align-items:flex-start;border:1px solid var(--line);border-radius:8px;padding:10px;background:var(--soft)}}li i{{flex:none;width:22px;height:22px;border-radius:50%;border:2px solid var(--line);font:700 12px/18px sans-serif;text-align:center}}li span{{display:block;color:var(--label);font-size:13px}}
.done i{{background:var(--ok);border-color:var(--ok);color:var(--card)}}.now{{border-color:var(--accent);background:var(--card)}}.now i{{border-color:var(--accent);color:var(--accent)}}.next b{{color:var(--label)}}@media(max-width:640px){{ol{{grid-template-columns:1fr}}}}</style></head><body><div class="shell">
<header><h1>Building Rattle</h1><span class="live {'past' if fresh>=240 and not published else ''}">{label}</span></header>
<div class="metrics">{cards}</div>{big}<section class="card"><h2>The whole way, in order</h2><ol>{flow}</ol></section><section class="card"><h2>What happened</h2>{events}</section>
<p class="note">The machine keeps running while it makes progress, whatever the time or cost. It is given back when both builds are saved, or after 30 minutes of doing nothing.</p></div></body></html>'''
    target=HERE/'live.html';part=HERE/'.live.part';part.write_text(out);part.chmod(0o644);part.replace(target);return published or gone


if __name__=='__main__':
    while True:
        read();over=draw()
        if 'loop' not in sys.argv or over:break
        time.sleep(60)
