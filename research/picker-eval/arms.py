"""Compares arms of the picking eval: each arm is a list of run folders under $EVAL/eval, e.g. old=old,old2 new=new3,new4.
usage: EVAL=<dir> python3 -I arms.py old=old,old2 new=new3,new4"""
import json, os, re, statistics, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.argv, args = sys.argv[:1], sys.argv[1:]
import analyze as A
PODCAST = list(A.VIDS)
SETUP = re.compile(r"^(?:(?:and|but|so|well|okay|alright|now,)\s+)*(then|that'?s why|that is why|which is why|which means|because|the next one|next one|now the next)\b", re.I)
LEAD = re.compile(r"^(and|but|so|well|okay|alright|now,|um|uh)\b", re.I)

def rows(sides, top=None):
    out = []
    for side in sides:
        for v in PODCAST:
            p, t, m = A.load(side, v)
            n = p['made_from']['model']['settled']['count']
            for k in p['picks'][:top or n]:
                sn = t['sentences']
                first, last = sn[k['first'] - 1]['text'], sn[k['last'] - 1]['text'].strip()
                out.append(dict(side=side, v=v, first=first, last=last, len=k['end'] - k['start'], kind=A.kind(first), note=k.get('opening_note') or '',
                                title=k['title'], hook_type=k.get('hook_type')))
    return out

def summ(rs):
    n = len(rs)
    pct = lambda f: round(100 * sum(1 for r in rs if f(r)) / n)
    def ends_ok(r):  # a full stop, "!" or a tag question ("..., right?"); not a real question or an unfinished thought
        last = r['last'].rstrip('"”’) ')
        if last.endswith('?'):
            return ',' in last and len(last.rsplit(',', 1)[1].split()) <= 2
        return last[-1:] in '.!' and not last.endswith('...')
    return dict(n=n,
        strong_start_pct=pct(lambda r: r['kind'] in ('question', 'quote', 'command')),
        question_pct=pct(lambda r: r['kind'] == 'question'),
        warmup_start_pct=pct(lambda r: LEAD.match(r['first'])),
        depends_on_setup_pct=pct(lambda r: SETUP.match(r['first'])),
        ends_on_question_or_unfinished_pct=pct(lambda r: not ends_ok(r)),
        extended_to_question=sum(1 for r in rs if 'open on the question' in r['note']),
        extended_to_statement=sum(1 for r in rs if 'to include what it answers' in r['note']),
        end_moved=sum(1 for r in rs if 'the end was moved' in r['note']),
        end_unmended=sum(1 for r in rs if 'could not be mended' in r['note']),
        len_median=round(statistics.median(r['len'] for r in rs)), len_30_45_pct=pct(lambda r: 30 <= r['len'] <= 45), len_over50_pct=pct(lambda r: r['len'] > 50))

for arm in args:
    name, sides = arm.split('=')
    print(name, json.dumps(summ(rows(sides.split(',')))))
