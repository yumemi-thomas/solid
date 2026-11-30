// A string with a lone surrogate has no UTF-8 text to fold into the markup: it is written at
// runtime, in every mode, as any value that does not fold is. Legacy did the same; the rebuild
// refused it.
export const attribute = <div title={"\uD800"} />;
export const child = <p>{"a\uDC00"}</p>;
export const component = <C label={"\uD800"} />;
declare function C(props: { label: string }): any;
