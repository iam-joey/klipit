"""Per-video and pooled comparison of old and new picks on the real podcasts.
usage: EVAL=<eval-homes dir with a symlink eval -> .> EVAL_VIDS=youtube-a,youtube-b python3 -I real.py old=<side> new=<side>"""
import json, os, re, statistics, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
args = dict(a.split('=') for a in sys.argv[1:]); sys.argv = sys.argv[:1]
import analyze as A, arms
VIDS = list(A.VIDS); arms.PODCAST = VIDS

TOPICS = {
 'relationships/love': r"\b(love|loved|relationship|relationships|partner|wife|husband|girlfriend|boyfriend|marriage|married|dating|divorce|romantic|breakup)\b",
 'self-worth/confidence': r"\b(confidence|confident|self[- ]worth|self[- ]esteem|insecure|insecurity|worthy|worthless|believe in yourself|imposter|shame|ashamed|self[- ]love|comparing yourself)\b",
 'money/business': r"\b(money|rich|wealth|wealthy|income|salary|business|startup|profit|revenue|invest|investing|customers?|founder|billion|million|market)\b",
 'mind/habits/discipline': r"\b(mindset|habit|habits|discipline|motivation|subconscious|focus|routine|procrastinat\w*|goal|goals|resilience)\b",
 'brain/health': r"\b(brain|sleep|anxiety|depression|trauma|therapy|health|dopamine|mental|stress|memory|exercise|diet|body)\b",
}
def topic(text):
    t = text.lower()
    scores = {k: len(re.findall(p, t)) for k, p in TOPICS.items()}
    best = max(scores, key=scores.get)
    return best if scores[best] >= 2 else 'other'

def picks_of(side, v):
    p, t, m = A.load(side, v)
    n = p['made_from']['model']['settled']['count']
    sn = t['sentences']
    out = []
    for k in p['picks'][:n]:
        text = ' '.join(sn[i - 1]['text'] for i in range(k['first'], k['last'] + 1))
        out.append(dict(k=k, text=text, first=sn[k['first'] - 1]['text'], last=sn[k['last'] - 1]['text'], topic=topic(text),
                        peak=A.peak(m['scores'], k['start'], k['end'])))
    return out, p

def line(label, s):
    keys = ['n', 'strong_start_pct', 'question_pct', 'warmup_start_pct', 'ends_on_question_or_unfinished_pct', 'extended_to_question', 'extended_to_statement', 'end_moved', 'end_unmended', 'len_median', 'len_30_45_pct', 'len_over50_pct']
    print(f"{label:28}", ' '.join(f"{k}={s[k]}" for k in keys))

old, new = args['old'], args['new']
print('### pooled', len(VIDS), 'videos')
for name, side in (('old', old), ('new', new)):
    rows = []
    for v in VIDS: rows += arms.rows([side], None) if False else []
    allrows = arms.rows([side])
    s = arms.summ(allrows); line(name, s)
    pk = [x['peak'] for v in VIDS for x in picks_of(side, v)[0] if x['peak'] is not None]
    print(f"{'':28}peak_first_half={round(100*sum(1 for x in pk if x<=0.5)/len(pk))}% peak_last15={round(100*sum(1 for x in pk if x>=0.85)/len(pk))}% (clips with a peak: {len(pk)})")
    from collections import Counter
    c = Counter(x['topic'] for v in VIDS for x in picks_of(side, v)[0]); n = sum(c.values())
    print(f"{'':28}topics: " + ', '.join(f"{k} {round(100*v/n)}%" for k, v in c.most_common()))
    if name == 'new':
        h = Counter(str(x['k'].get('hook_type')) for v in VIDS for x in picks_of(side, v)[0]); print(f"{'':28}hook_type: {dict(h)}")
print()
for v in VIDS:
    print('###', v)
    for name, side in (('old', old), ('new', new)):
        rs = [r for r in arms.rows([side]) if r['v'] == v]
        line(name, arms.summ(rs))
    ps, p = picks_of(new, v)
    ranked = sorted(ps, key=lambda x: -x['k']['total'])
    for label, group in (('BEST', ranked[:2]), ('WORST', ranked[-2:])):
        for x in group:
            k = x['k']
            print(f"  {label} {k['total']} {k['end']-k['start']:.0f}s {k.get('hook_type')} [{x['topic']}] \"{k['title']}\"\n        FIRST: {x['first'][:110]}\n        LAST : {x['last'][-90:]}\n        SHARE: {k.get('share_reason')} | note: {k.get('opening_note')}")
