import json, re, sys, statistics, os
S=os.environ['EVAL']
VIDS=os.environ['EVAL_VIDS'].split(',') if os.environ.get('EVAL_VIDS') else (sys.argv[1:] or ['youtube-gbeXe_o-Xf4','youtube-z08stOX8qes','youtube-Ajqs89SzDJ0'])
IMPER={'stop','don','become','never','ask','start','try','look','imagine','remember','think','let','take','make','be','do','give','stay','keep','listen','watch','forget','focus','write','say','tell','use','go','find','choose','learn','practice','speak','pause','breathe','get','put','if'}
FILLER={'so','and','but','well','okay','ok','yeah','um','uh','hi','hello','welcome','alright','right','now','like','because','which','that','then'}
def load(side,v):
    d=f'{S}/eval/{side}/videos/{v}'
    p=json.load(open(d+'/picks.json')); t=json.load(open(d+'/transcript.json')); m=json.load(open(d+'/moments.json'))
    return p,t,m
def kind(text):
    w=re.findall(r"[A-Za-z']+",text.lower())
    if not w: return 'other'
    if '?' in text: return 'question'
    if re.search(r"\bquote\b|\bthey say\b|\bpeople say\b|\bsaying\b|\bsaid\b.*[\"“]",text.lower()): return 'quote'
    if w[0] in FILLER: return 'warmup'
    if w[0] in IMPER and w[0] not in ('if',) and len(w)<=14: return 'command'
    if len(w)<=12: return 'short_claim'
    return 'long_other'
def peak(scores,s,e):
    clip=scores[int(s):int(e+0.999)]
    if len(clip)<3: return None
    best=max(range(len(clip)-2),key=lambda i:sum(clip[i:i+3]))
    if sum(clip[best:best+3])/3<0.5: return None
    return (best+1.5)/len(clip)
def early(scores,s,e):
    c=scores[int(s):int(min(e,s+10))+1]
    return sum(c)/len(c) if c else None
def stats(side,top=None):
    rows=[]
    for v in VIDS:
        p,t,m=load(side,v)
        n=p['made_from']['model']['settled']['count']
        picks=p['picks'][:top or n]
        for k in picks:
            sent=t['sentences'][k['first']-1]
            w=t['words'][sent['first_word']]
            rows.append(dict(v=v,first=k['first'],text=sent['text'],kind=kind(sent['text']),line_s=sent['end']-sent['start'],
              latency=w['start']-k['start'],len=k['end']-k['start'],peak=peak(m['scores'],k['start'],k['end']),early=early(m['scores'],k['start'],k['end']),
              start=k['start'],end=k['end'],hook_type=k.get('hook_type'),cat=k['category'],total=k['total'],share=k.get('share_reason'),title=k['title'],sc=k['scores']))
    return rows
def summ(rows):
    n=len(rows)
    f=lambda pred:round(100*sum(1 for r in rows if pred(r))/n)
    pk=[r['peak'] for r in rows if r['peak'] is not None]
    return dict(n=n,
      strong_start_pct=f(lambda r:r['kind'] in('question','quote','command')),
      question_pct=f(lambda r:r['kind']=='question'),quote_pct=f(lambda r:r['kind']=='quote'),command_pct=f(lambda r:r['kind']=='command'),
      warmup_pct=f(lambda r:r['kind']=='warmup'),long_other_pct=f(lambda r:r['kind']=='long_other'),
      first_line_s_median=round(statistics.median(r['line_s'] for r in rows),1),
      latency_max=round(max(r['latency'] for r in rows),2),
      len_median=round(statistics.median(r['len'] for r in rows)),len_mean=round(statistics.mean(r['len'] for r in rows),1),
      len_30_45_pct=f(lambda r:30<=r['len']<=45),len_over50_pct=f(lambda r:r['len']>50),
      peak_known=len(pk),peak_first_half_pct=round(100*sum(1 for x in pk if x<=0.5)/len(pk)) if pk else None,peak_last15_pct=round(100*sum(1 for x in pk if x>=0.85)/len(pk)) if pk else None,
      early_energy_mean=round(statistics.mean(r['early'] for r in rows if r['early'] is not None),2),
      cats={c:sum(1 for r in rows if r['cat']==c) for c in sorted({r['cat'] for r in rows})},
      hook_types={c:sum(1 for r in rows if r['hook_type']==c) for c in sorted({str(r['hook_type']) for r in rows}) } if False else None)
if __name__=='__main__':
    for top,label in ((None,'best N (the count asked)'),(99,'all candidates')):
        print('###',label)
        for side in ('old','new'):
            print(side,json.dumps(summ(stats(side,top)),indent=None))
    print()
    for side in ('old','new'):
        print('==',side)
        for r in stats(side):
            print(f"{r['v'][8:14]} {r['start']:6.0f}-{r['end']:6.0f} {r['len']:3.0f}s tot {r['total']} {r['kind']:11} {str(r['hook_type']):10} | {r['text'][:90]}")
