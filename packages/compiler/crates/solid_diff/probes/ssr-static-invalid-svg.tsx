// An SVG root is validated inside an `<svg>`.
export const fine = <g><path d="M0 0" /></g>;
export const invalid = (
  <g>
    <p>
      <div>bad</div>
    </p>
  </g>
);
