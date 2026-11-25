import sys,json,statistics
sys.argv=[sys.argv[0]]
import os; sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import analyze as A
PODCAST=list(A.VIDS)
def pooled(sides,top=None,vids=None):
    A.VIDS=vids or PODCAST
    rows=[]
    for s in sides: rows+=A.stats(s,top)
    return rows
for label,top in (('best N',None),('all candidates',99)):
    print('###',label)
    for name,sides in (('old',['old','old2']),('new',['new','new2'])):
        print(name,'| runs:',len(sides)); print(json.dumps(A.summ(pooled(sides,top))))
    for s in ('old','old2','new','new2'):
        r=A.stats(s,top); x=A.summ(r); print(' ',s,'n',x['n'],'strong',x['strong_start_pct'],'warm',x['warmup_pct'],'len_med',x['len_median'],'peak_first_half',x['peak_first_half_pct'],'last15',x['peak_last15_pct'],'line_s',x['first_line_s_median'])
print()
print('### gaming (kR8bh) best N')
for name,sides in (('old',['old','old2']),('new',['new','new2'])):
    print(name,json.dumps(A.summ(pooled(sides,None,['youtube-kR8bhkVAgBY']))))
# hook types of new picks
rows=pooled(['new','new2'],None)
from collections import Counter
print('new hook_type model-reported:',Counter(r['hook_type'] for r in rows))
# agreement of model-reported vs heuristic
print('type vs heuristic:',Counter((r['hook_type'],r['kind']) for r in rows).most_common(12))
# nudge averages
for side in ('new','new2'):
    for v in A.VIDS:
        p,t,m=A.load(side,v)
        print(side,v[8:14],[ (k['total'],k['nudge'],k.get('early_energy') and round(k['early_energy'],2),k.get('peak_at') and round(k['peak_at'],2)) for k in p['picks'][:5]])
