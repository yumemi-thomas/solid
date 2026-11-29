// A module mixing implemented roots with one the rebuild does not implement (a component):
// it falls back whole.
declare const Comp: () => any;
export const supported = <div class="static">static</div>;
export const alsoSupported = <my-element>setup</my-element>;
export const dynamic = (value: string) => <div>{value}</div>;
export const component = <Comp />;
export const afterComponent = <p>after</p>;
