"""Short and long picks on the six real podcasts: counts, lengths, how the clips start and end.
usage: python3 -I lengths.py <eval home with videos/youtube-*> [more homes...]
Each home is one run (the old one made every clip 30-45 s; a new one has short and long picks). The best clips are the
count asked for (split between the kinds in a new run); "all" is every candidate that passed the checks."""
import json, os, re, statistics, sys

STRONG = ('question', 'quote', 'command')  # the same words analyze.py counts as a strong first line
IMPER = {'stop', 'don', 'become', 'never', 'ask', 'start', 'try', 'look', 'imagine', 'remember', 'think', 'let', 'take', 'make', 'be', 'do', 'give', 'stay', 'keep', 'listen', 'watch', 'forget', 'focus', 'write', 'say', 'tell', 'use', 'go', 'find', 'choose', 'learn', 'practice', 'speak', 'pause', 'breathe', 'get', 'put'}
FILLER = {'so', 'and', 'but', 'well', 'okay', 'ok', 'yeah', 'um', 'uh', 'hi', 'hello', 'welcome', 'alright', 'right', 'now', 'like', 'because', 'which', 'that', 'then'}
DANGLING = {'and', 'but', 'so', 'because', 'which', 'that', 'to', 'the', 'a', 'of', 'or', 'if', 'with', 'as'}


def opens_with(text):
    words = re.findall(r"[A-Za-z']+", text.lower())
    if not words:
        return 'other'
    if '?' in text:
        return 'question'
    if re.search(r"\bquote\b|\bthey say\b|\bpeople say\b|\bsaying\b|\bsaid\b.*[\"“]", text.lower()):
        return 'quote'
    if words[0] in FILLER:
        return 'warmup'
    if words[0] in IMPER and len(words) <= 14:
        return 'command'
    return 'short_claim' if len(words) <= 12 else 'long_other'


def dangling(text):
    text = text.strip().rstrip('"”’) ')
    last = (re.findall(r"[A-Za-z']+", text.lower()) or [''])[-1]
    tag = text.endswith('?') and ',' in text and len(text.rsplit(',', 1)[1].split()) <= 2
    return (text.endswith('?') and not tag) or not text.endswith(('.', '!', '?')) or text.endswith('...') or last in DANGLING


def quartiles(values):
    values = sorted(values)
    q = statistics.quantiles(values, n=4, method='inclusive') if len(values) > 1 else [values[0]] * 3
    return f"{values[0]:.0f} / {q[0]:.0f} / {q[1]:.0f} / {q[2]:.0f} / {values[-1]:.0f}"


def rows_of(home, video, best_only):
    base = f'{home}/videos/{video}'
    picks, transcript = json.load(open(base + '/picks.json')), json.load(open(base + '/transcript.json'))
    sentences = transcript['sentences']
    chosen = picks.get('chosen')
    count = chosen if chosen is not None else picks['made_from']['model']['settled']['count']
    rows = []
    for rank, pick in enumerate(picks['picks'][:count] if best_only else picks['picks']):
        first, last = sentences[pick['first'] - 1], sentences[pick['last'] - 1]
        rows.append(dict(
            video=video, rank=rank, kind=pick.get('length_kind') or 'untyped', seconds=pick['end'] - pick['start'],
            opens=opens_with(first['text']), first_line_s=first['end'] - first['start'], hook=pick['scores']['hook'],
            hook_type=pick.get('hook_type'), dangling=dangling(last['text']), unmended='could not be mended' in (pick.get('opening_note') or ''),
            first=first['text'], last=last['text'], title=pick['title'], total=pick['total'], note=pick.get('opening_note')))
    return rows


def describe(label, rows):
    if not rows:
        print(f"  {label:7} none")
        return
    n = len(rows)
    pct = lambda pred: round(100 * sum(1 for r in rows if pred(r)) / n)
    print(f"  {label:7} n={n:3}  seconds min/q1/median/q3/max = {quartiles([r['seconds'] for r in rows])}")
    print(f"          strong first line (question/quote/command) {pct(lambda r: r['opens'] in STRONG)}% · no warm-up {pct(lambda r: r['opens'] != 'warmup')}% · "
          f"first line <= 4 s {pct(lambda r: r['first_line_s'] <= 4)}% · hook score >= 7 {pct(lambda r: r['hook'] >= 7)}% · "
          f"dangling end {sum(1 for r in rows if r['dangling'])} ({pct(lambda r: r['dangling'])}%) · unmended {sum(1 for r in rows if r['unmended'])}")


def main(homes):
    for home in homes:
        videos = sorted(d for d in os.listdir(home + '/videos') if d.startswith('youtube-'))
        for best_only in (True, False):
            print(f"\n### {home.rstrip('/').split('/')[-1]} — {'best clips' if best_only else 'all candidates'}")
            every = []
            for video in videos:
                rows = rows_of(home, video, best_only)
                every += rows
                kinds = sorted({r['kind'] for r in rows})
                print(f"{video}: " + ', '.join(f"{sum(1 for r in rows if r['kind'] == k)} {k}" for k in kinds))
            for kind in sorted({r['kind'] for r in every}):
                describe(kind, [r for r in every if r['kind'] == kind])
            under_30 = sum(1 for r in every if r['seconds'] <= 30)
            print(f"  clips of 30 s or less: {under_30} of {len(every)}")


if __name__ == '__main__':
    main(sys.argv[1:])
