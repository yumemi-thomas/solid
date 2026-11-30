// solid-fuzz seed 0x5eed, iteration 1419 (a mutation of dom-removed-nested.tsx): the nested root's
// error is the first in source order (legacy reported the next statement's). An intended
// difference: docs/batch-5-numbering-design.md §5.2(c).
declare const f: () => void, x: boolean;
export const outer = <div title={x ? <b bool:hidden={x} /> : "none"}>{x}</div>;{
}export const next = <p oncapture:click={f} />;
