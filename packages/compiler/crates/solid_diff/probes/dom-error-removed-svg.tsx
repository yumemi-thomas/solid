// Removed attributes on SVG and custom elements.
declare const x: boolean;
export const a = (
  <svg>
    <circle attr:r="1" />
  </svg>
);
export const b = <my-element use:tip prop:value={x} />;
