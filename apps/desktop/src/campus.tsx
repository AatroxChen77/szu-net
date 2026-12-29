// Decorative lakeside skyline. All connection information lives in the text.
export function Campus() {
  return (
    <svg
      className="campus"
      aria-hidden="true"
      viewBox="0 0 440 190"
      preserveAspectRatio="xMaxYMax meet"
    >
      <defs>
        <linearGradient id="lake" x2="0" y2="1">
          <stop stopColor="var(--lake)" />
          <stop offset="1" stopColor="var(--sky)" />
        </linearGradient>
        <g id="tower">
          <path d="M0 0h21v64H0z" fill="var(--ridge)" />
          <path d="M0 0l8 -4h18L21 0zM21 0l5 -4v68h-5z" fill="var(--shore)" />
          {Array.from({ length: 10 }, (_, i) => (
            <path
              key={i}
              d={"M3 " + (5 + i * 6) + "h15"}
              stroke="var(--sky)"
              strokeWidth="1.6"
              opacity=".68"
            />
          ))}
        </g>
        <g id="trees" fill="currentColor">
          <circle cx="0" cy="0" r="5" />
          <circle cx="9" cy="-3" r="7" />
          <circle cx="17" r="6" />
          <circle cx="25" cy="-2" r="5" />
        </g>
      </defs>
      <g className="night" fill="var(--sun)">
        <circle cx="288" cy="58" r="47" opacity=".06" />
        <circle cx="288" cy="58" r="34" opacity=".1" />
        <path d="M295 36a23 23 0 1 0 15 30a21 21 0 0 1-15-30" />
        <path
          d="M217 45h9m-4.5 -4.5v9M384 29h7m-3.5 -3.5v7M327 50h6m-3 -3v6"
          stroke="var(--sun)"
          strokeLinecap="round"
        />
        {[
          [245, 26],
          [193, 55],
          [268, 84],
          [405, 49],
          [380, 62],
          [246, 67],
          [337, 28],
          [303, 16],
          [231, 79],
          [182, 33],
        ].map(([x, y]) => (
          <circle key={x} cx={x} cy={y} r="1.35" opacity=".8" />
        ))}
      </g>
      <g className="day" fill="var(--sun)">
        <circle cx="289" cy="76" r="69" opacity=".12" />
        <circle cx="289" cy="76" r="53" opacity=".24" />
        <circle cx="289" cy="76" r="37" />
      </g>
      <g
        className="day"
        stroke="var(--shore)"
        fill="none"
        strokeLinecap="round"
        strokeWidth="1.5"
      >
        <path d="M194 50q5 -1 8 4q2 -6 8 -7m11 -11q4 0 6 3q2 -4 6 -5m-6 30q3 -1 6 2q1 -4 5 -4" />
      </g>
      <path
        d="M0 137Q87 128 142 94T242 95Q275 117 323 86T440 42V150H0"
        fill="var(--far)"
      />
      <path
        d="M0 144Q90 105 150 114T237 112T334 97T440 77V150H0"
        fill="var(--ridge)"
        opacity=".58"
      />
      <g fill="var(--ridge)">
        <path d="M170 145v-24h16v-9h11v17h17v-28h12v24h27v-14h18v22h21v-24h15V97h11v33h41V90h14v19h22V83h15v62Z" />
        <use href="#tower" x="318" y="77" />
        <use href="#tower" x="349" y="60" />
        <path d="M356 58V37h2v21zm8 0V49h2v9z" />
      </g>
      <path
        className="night"
        stroke="var(--sun)"
        opacity=".8"
        strokeWidth="2"
        d="M321 82h6m2 12h7m-13 12h5m24 -41h9m-4 12h10m-14 18h6m1 18h7m-14 -6h4"
      />
      <g color="var(--shore)">
        <use href="#trees" x="160" y="141" />
        <use href="#trees" x="189" y="139" />
        <use href="#trees" x="217" y="142" />
        <use href="#trees" x="317" y="134" />
        <use href="#trees" x="348" y="131" />
        <use href="#trees" x="378" y="128" />
        <use href="#trees" x="406" y="126" />
      </g>
      <path d="M0 144H440v46H0z" fill="url(#lake)" />
      <path
        d="M0 144Q103 136 177 140L231 144L150 149H0M283 144L340 131L440 122V154L375 150Z"
        fill="var(--shore)"
      />
      <path
        d="M180 145Q244 100 317 145H302Q245 114 195 145Z"
        fill="var(--shore)"
      />
      <path
        d="M185 137Q244 98 312 137"
        fill="none"
        stroke="var(--shore)"
        strokeWidth="1.6"
      />
      <path
        d="M160 157h48m12 -7h29m17 9h41m-82 7h49m-8 10h25m29 -12h42m10 -7h48"
        stroke="var(--sky)"
        strokeWidth="2"
        strokeLinecap="round"
      />
      <path d="M440 161q-30 8 -43 9t-54 20h97Z" fill="var(--shore)" />
      <g color="var(--shore)">
        <use href="#trees" x="416" y="166" />
        <use href="#trees" x="386" y="178" />
      </g>
    </svg>
  );
}
