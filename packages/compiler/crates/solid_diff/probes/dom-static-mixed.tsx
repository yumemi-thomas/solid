// A module mixing implemented roots with one the rebuild does not implement (JSX in a prop, a
// nested root): it falls back whole.
declare const Comp: (props: any) => any;
export const supported = <div class="static">static</div>;
export const alsoSupported = <my-element>setup</my-element>;
export const dynamic = (value: string) => <div>{value}</div>;
export const component = <Comp />;
export const nested = <Comp render={<p>nested</p>} />;
export const afterComponent = <p>after</p>;
