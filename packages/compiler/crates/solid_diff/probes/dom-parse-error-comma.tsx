// The comma operator in a JSX expression: the parser reports it, and both compilers ignore it.
declare const x: number, y: number;
export const a = <div>{(x, y)}</div>;
