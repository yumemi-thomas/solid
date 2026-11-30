// A `class` or `style` object with a key that has no text (a BigInt, a string with a lone
// surrogate) is written whole, for the runtime to read, as one with a spread is. Legacy dropped
// the BigInt class (`1`) in DOM and SSR output; the rebuild refused SSR.
export const classes = <div class={{ 1n: true, b: c() }} />;
export const styles = <div style={{ "\uD800": "red", color: c() }} />;
export const plain = <div class={{ 2n: true }} />;
declare function c(): boolean;
