// A bare comma expression in a JSX container: reported by the parser, ignored by both compilers.
declare const x: number, y: number;
export const a = <div>{x, y}</div>;
