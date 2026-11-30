// A module mixing implemented roots with one the rebuild does not implement (JSX in an
// expression legacy copies): it falls back whole.
declare const Comp: (props: any) => any;
export const supported = <div class="static">static</div>;
export const alsoSupported = <my-element>setup</my-element>;
export const dynamic = (value: string) => <div>{value}</div>;
export const component = <Comp />;
export const nested = <Comp render={<p>nested</p>} />;
export const spread = (props: object) => <p {...props} />;
export const dropped = (f: () => void) => <button onClick={[f, 1, <i />]} />;
export const copied = (f: any) => <div>{f(<i />) && <b>{f.x}</b>}</div>;
export const afterComponent = <p>after</p>;
