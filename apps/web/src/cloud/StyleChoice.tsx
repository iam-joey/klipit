// The look of "Edit my video", chosen from two small moving samples. The samples are drawn here: a made-up speaker, no footage of anybody's.

const STYLES = [
  { simple: true, words: "Simple (captions + zooms)" },
  { simple: false, words: "Plain (captions only)" },
];

/** A tall picture of someone talking, with captions that change; the simple one also opens with words and comes closer for a while. */
function Sample({ simple }: { simple: boolean }) {
  return (
    <svg className={simple ? "style-sample simple" : "style-sample"} viewBox="0 0 90 160" aria-hidden="true" focusable="false">
      <rect width="90" height="160" fill="#2b3a4a" />
      <g className="style-person">
        <path d="M14 160c0-34 12-50 31-50s31 16 31 50z" fill="#8fa3b8" />
        <circle cx="45" cy="80" r="22" fill="#d9c3ac" />
      </g>
      {simple ? (
        <g className="style-opening">
          <rect x="12" y="16" width="66" height="20" rx="4" fill="#fff" />
          <text x="45" y="30" textAnchor="middle" fill="#111">
            Start today
          </text>
        </g>
      ) : null}
      <g fontWeight="700" textAnchor="middle" fill="#fff" stroke="#000" strokeWidth="2.5" paintOrder="stroke">
        <text className="style-line first" x="45" y="134">
          one small <tspan fill={simple ? "#ffd60a" : undefined}>step</tspan>
        </text>
        <text className="style-line second" x="45" y="134">
          is <tspan fill={simple ? "#ffd60a" : undefined}>enough</tspan> now
        </text>
      </g>
    </svg>
  );
}

export function StyleChoice({ simple, onChange }: { simple: boolean; onChange: (simple: boolean) => void }) {
  return (
    <fieldset className="style-choice">
      <legend>Style</legend>
      {STYLES.map((style) => (
        <label key={style.words} className="style-tile">
          <Sample simple={style.simple} />
          <span>
            <input type="radio" name="edit-style" checked={simple === style.simple} onChange={() => onChange(style.simple)} />
            {style.words}
          </span>
        </label>
      ))}
    </fieldset>
  );
}
