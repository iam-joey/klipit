"""Shorts (15-25 s clips) on the six real podcasts: how they start and end, and what a topic changes.
usage: python3 -I shorts.py <eval home> [<eval home> ...]       how the best shorts open and close, per home
       python3 -I shorts.py --list <eval home> [video...]       the first and last line of every best short
       python3 -I shorts.py --topic <home with topic> <home without> <video> <word,word,...>   what a topic changed
       python3 -I shorts.py --judge <home,home,...> <video> <topic>      three fresh model requests say how many of the best picks are about the topic

The "start" measured is the one a viewer gets: the first sentence with the lead-in the cut takes off (a "so" or "yeah" followed by
silence) already removed, the way clips/cleanup.rs does it. "Strong" is what the Instagram study says did best: a question, a quote
or a saying, a command. The old measure of lengths.py (the raw first sentence) is printed beside it so runs can be compared."""
import json, os, re, statistics, sys

LEAD_IN = {'and', 'but', 'so', 'well', 'okay', 'alright', 'now', 'yeah', 'yes', 'right', 'like'}
GAP = 0.15
FILLERS = {'um', 'uh', 'erm', 'hmm'}
STRONG = ('question', 'quote', 'command')
QUOTE = ('people say', 'they say', 'the saying', 'once said', 'famously said', 'always say', 'the quote', 'a saying', 'someone said', 'somebody said')
COMMAND = ('stop', "don't", 'do not', 'never', 'start', 'imagine', 'remember', 'ask', 'try', 'listen', 'forget', 'focus', 'learn', 'choose', 'stay', 'keep',
           'become', 'be', 'give', 'write', 'you need to', 'you have to', 'you must', 'you should', 'you gotta', 'pick', 'say')
WARMUP = {'so', 'and', 'but', 'well', 'okay', 'ok', 'yeah', 'um', 'uh', 'hi', 'hello', 'welcome', 'alright', 'right', 'now', 'like', 'because', 'which', 'that', 'then'}
DANGLING = {'and', 'but', 'so', 'because', 'which', 'that', 'to', 'the', 'a', 'of', 'or', 'if', 'with', 'as'}
# Wider than the engine's list on purpose: the check must not be the thing that was tuned.
REPLY = {'yeah', 'yes', 'yep', 'right', 'exactly', 'mhmm', 'mm', 'hmm', 'okay', 'ok', 'wow', 'true', 'sure', 'absolutely', 'totally', 'definitely', 'really',
         'interesting', 'amazing', 'incredible', 'crazy', 'insane', 'nice', 'cool', 'great', 'correct', 'indeed', 'no', 'oh', 'god', 'my', 'i', 'know', "that's",
         'thank', 'you', 'thanks', 'haha', 'laughs', 'uh-huh', 'so', 'just', 'it', 'is', 'that'}


def plain(text):
    return re.findall(r"[a-z0-9']+", text.lower().replace('’', "'"))


def old_opens(text):  # lengths.py, unchanged in meaning: the raw first sentence
    words = plain(text)
    imper = {'stop', 'don', 'become', 'never', 'ask', 'start', 'try', 'look', 'imagine', 'remember', 'think', 'let', 'take', 'make', 'be', 'do', 'give', 'stay', 'keep', 'listen',
             'watch', 'forget', 'focus', 'write', 'say', 'tell', 'use', 'go', 'find', 'choose', 'learn', 'practice', 'speak', 'pause', 'breathe', 'get', 'put'}
    if not words:
        return 'other'
    if '?' in text:
        return 'question'
    if re.search(r"\bquote\b|\bthey say\b|\bpeople say\b|\bsaying\b|\bsaid\b.*[\"“]", text.lower()):
        return 'quote'
    if words[0] in WARMUP:
        return 'warmup'
    if words[0] in imper and len(words) <= 14:
        return 'command'
    return 'short_claim' if len(words) <= 12 else 'long_other'


def effective_start(sentence, words):
    """The words the viewer hears first: fillers and a cuttable lead-in removed."""
    spoken = [w for w in words[sentence['first_word']:sentence['first_word'] + sentence['word_count']] if re.sub(r'\W', '', w['text'].lower()) not in FILLERS]
    lead = 0
    for w in spoken[:3]:
        token = re.sub(r'[^a-z0-9]', '', w['text'].lower())
        if token in LEAD_IN and (token not in ('yes', 'right', 'like', 'now') or w['text'].rstrip().endswith(',')):
            lead += 1
        else:
            break
    if lead and len(spoken) - lead >= 2 and spoken[lead]['start'] - spoken[lead - 1]['end'] >= GAP:
        spoken = spoken[lead:]
    return ' '.join(w['text'] for w in spoken)


def strong(text):
    p = ' '.join(plain(text))
    tag = text.rstrip().endswith('?') and ',' in text and len(text.rsplit(',', 1)[1].split()) <= 2
    if text.rstrip().endswith('?') and not tag:
        return 'question'
    if any(m in p for m in QUOTE):
        return 'quote'
    ws = plain(text)
    if len(ws) <= 14 and any(p == c or p.startswith(c + ' ') for c in COMMAND):
        return 'command'
    return None


def dangling(text):
    text = text.strip().rstrip('"”’) ')
    last = (plain(text) or [''])[-1]
    tag = text.endswith('?') and ',' in text and len(text.rsplit(',', 1)[1].split()) <= 2
    return (text.endswith('?') and not tag) or not text.endswith(('.', '!', '?')) or text.endswith('...') or last in DANGLING


def reply(text):
    ws = plain(text)
    return bool(ws) and len(ws) <= 4 and all(w in REPLY for w in ws)


def quartiles(values):
    values = sorted(values)
    q = statistics.quantiles(values, n=4, method='inclusive') if len(values) > 1 else [values[0]] * 3
    return f"{values[0]:.0f} / {q[0]:.0f} / {q[1]:.0f} / {q[2]:.0f} / {values[-1]:.0f}"


def best_shorts(home, video):
    base = f'{home}/videos/{video}'
    picks, transcript = json.load(open(base + '/picks.json')), json.load(open(base + '/transcript.json'))
    sentences, words = transcript['sentences'], transcript['words']
    chosen = picks.get('chosen') or picks['made_from']['model']['settled']['count']
    rows = []
    for rank, pick in enumerate(picks['picks'][:chosen]):
        if pick.get('length_kind') != 'short':
            continue
        first, last = sentences[pick['first'] - 1], sentences[pick['last'] - 1]
        seen = effective_start(first, words)
        rows.append(dict(video=video, rank=rank, seconds=pick['end'] - pick['start'], hook=pick['scores']['hook'], total=pick['total'], hook_type=pick.get('hook_type'),
                         raw_first=first['text'], seen_first=seen, last=last['text'], title=pick['title'], note=pick.get('opening_note'),
                         raw_open=old_opens(first['text']), raw_filler=(plain(first['text']) or [''])[0] in WARMUP, seen_strong=strong(seen), seen_filler=(plain(seen) or [''])[0] in WARMUP,
                         dangling=dangling(last['text']), reply=reply(last['text']), adjustments=[a['reason'] for a in pick.get('adjustments', [])], start=pick['start'], end=pick['end']))
    return rows


def videos_of(home):
    return sorted(d for d in os.listdir(home + '/videos') if d.startswith('youtube-'))


def describe(home):
    rows = [r for v in videos_of(home) for r in best_shorts(home, v)]
    n = len(rows)
    pct = lambda pred: f"{round(100 * sum(1 for r in rows if pred(r)) / n)}% ({sum(1 for r in rows if pred(r))})"
    print(f"### {home.rstrip('/').split('/')[-1]}: {n} best shorts")
    print(f"  seconds min/q1/median/q3/max = {quartiles([r['seconds'] for r in rows])}")
    print(f"  starts on a strong line, as the viewer hears it (question/quote/command): {pct(lambda r: r['seen_strong'])}")
    print(f"  starts on a strong line, old measure on the raw first sentence:           {pct(lambda r: r['raw_open'] in STRONG)}")
    print(f"  starts on filler/warm-up as heard: {pct(lambda r: r['seen_filler'])}   (raw first sentence: {pct(lambda r: r['raw_filler'])})")
    print(f"  ends on a reply/backchannel: {pct(lambda r: r['reply'])}   dangling ending: {pct(lambda r: r['dangling'])}")
    hooks = [r['hook'] for r in rows]
    print(f"  hook score (after penalties) min/q1/median/q3/max = {quartiles(hooks)}; >= 7: {pct(lambda r: r['hook'] >= 7)}")
    print(f"  model's hook type: " + ', '.join(f"{k} {sum(1 for r in rows if r['hook_type'] == k)}" for k in sorted({str(r['hook_type']) for r in rows})))
    return rows


def listing(home, videos):
    for v in videos or videos_of(home):
        for r in best_shorts(home, v):
            print(f"{v[8:]} #{r['rank']:<2} {r['seconds']:3.0f}s h{r['hook']} {r['hook_type']}\n    FIRST: {r['seen_first'][:110]}\n    LAST:  {r['last'][-110:]}")


def topic(with_home, without_home, video, wanted):
    """How many of the best picks (shorts and longs together) are new with the topic, and how many are about it (the words)."""
    def best(home):
        base = f'{home}/videos/{video}'
        picks, transcript = json.load(open(base + '/picks.json')), json.load(open(base + '/transcript.json'))
        chosen = picks.get('chosen') or picks['made_from']['model']['settled']['count']
        out = []
        for pick in picks['picks'][:chosen]:
            text = ' '.join(s['text'] for s in transcript['sentences'][pick['first'] - 1:pick['last']]).lower()
            hits = sum(len(re.findall(r'\b' + re.escape(w), text)) for w in wanted)
            out.append(dict(span=(pick['start'], pick['end']), kind=pick.get('length_kind'), hits=hits, title=pick['title'], total=pick['total']))
        return out
    a, b = best(with_home), best(without_home)
    shared = lambda x, y: max(0.0, min(x[1], y[1]) - max(x[0], y[0]))
    same = sum(1 for p in a if any(q['kind'] == p['kind'] and shared(p['span'], q['span']) > 0.5 * min(p['span'][1] - p['span'][0], q['span'][1] - q['span'][0]) for q in b))
    for label, picks in (('with topic', a), ('without', b)):
        on = sum(1 for p in picks if p['hits'] >= 2)
        print(f"  {label:11} {len(picks)} best picks, {on} mention the topic words at least twice ({round(100 * on / len(picks))}%), mean hits {statistics.mean(p['hits'] for p in picks):.1f}")
    print(f"  picks that are the same moment in both: {same} of {len(a)}; changed: {len(a) - same}")
    for p in a:
        print(f"     + {p['kind']} {p['hits']:2} hits  [{p['total']}] {p['title']}")


def judge(home, video, wanted):
    """Which of the best picks are about `wanted`, by a separate request that sees only each clip's words and the topic."""
    import subprocess, tempfile
    base = f'{home}/videos/{video}'
    picks, transcript = json.load(open(base + '/picks.json')), json.load(open(base + '/transcript.json'))
    chosen = picks.get('chosen') or picks['made_from']['model']['settled']['count']
    best = picks['picks'][:chosen]
    listed = '\n\n'.join(f"id {i + 1}: " + ' '.join(s['text'] for s in transcript['sentences'][p['first'] - 1:p['last']])[:900] for i, p in enumerate(best))
    prompt = (f'Which of these clips from a podcast are mainly about "{wanted}"? A clip is about it when most of what is said concerns it, '
              f'not when it is mentioned in passing. Answer for every id with true or false.\n\n{listed}')
    schema = {'type': 'object', 'additionalProperties': False, 'required': ['clips'], 'properties': {'clips': {'type': 'array', 'items': {
        'type': 'object', 'additionalProperties': False, 'required': ['id', 'about'], 'properties': {'id': {'type': 'integer'}, 'about': {'type': 'boolean'}}}}}}
    with tempfile.TemporaryDirectory() as empty:
        out = subprocess.run(['claude', '-p', '--output-format', 'json', '--model', 'claude-sonnet-5-5', '--json-schema', json.dumps(schema), '--tools', '', '--no-session-persistence',
                              '--setting-sources', '', '--strict-mcp-config', '--disable-slash-commands'], input=prompt, capture_output=True, text=True, cwd=empty, timeout=600).stdout
    env = json.loads(out)
    answer = env.get('structured_output') or json.loads(env['result'])
    about = {c['id']: c['about'] for c in answer['clips']}
    n_on = sum(1 for i in range(1, len(best) + 1) if about.get(i))
    return len(best), n_on


if __name__ == '__main__':
    args = sys.argv[1:]
    if args and args[0] == '--list':
        listing(args[1], args[2:])
    elif args and args[0] == '--judge':
        # The judge is a model and varies from request to request: three requests, and the mean.
        for home in args[1].split(','):
            runs = [judge(home, args[2], args[3]) for _ in range(3)]
            mean = statistics.mean(on for _, on in runs)
            print(f"  {home.rstrip('/').split('/')[-1]:18} {args[2][8:]}: {mean:.1f} of {runs[0][0]} best picks are about \"{args[3]}\" ({round(100 * mean / runs[0][0])}%)   runs: {[on for _, on in runs]}")
    elif args and args[0] == '--topic':
        topic(args[1], args[2], args[3], args[4].split(','))
    else:
        for home in args:
            describe(home)
