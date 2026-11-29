// TypeScript wrappers around component inits are dropped from the output.
export const AsCast = (() => <div />) as Component;
export const Satisfied = ((props) => <div>{props.a}</div>) satisfies Component<{ a: 1 }>;
export const NonNull = (function Named() {
  return <div />;
})!;
export const Nested = ((() => <span />) as any) satisfies unknown;
export const Generic = <T,>(props: { item: T }): JSX.Element => <div>{String(props.item)}</div>;
export const AsyncArrow = async () => <div />;
export const TwoParams = (a, b) => <div />;
export const GeneratorExpression = function* () {};
export const Instantiated = factory<string>;
export const Called = factory<string>(1) as Thing;

export function Typed<T extends object = {}>(this: void, props: T): JSX.Element {
  return <div {...props} />;
}
