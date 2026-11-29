// A module mixing static roots with one the rebuild does not implement: it falls back whole.
export const supported = <div class="static">static</div>;
export const alsoSupported = <my-element>setup</my-element>;
export const dynamic = (value: string) => <div>{value}</div>;
export const afterDynamic = <p>after</p>;
