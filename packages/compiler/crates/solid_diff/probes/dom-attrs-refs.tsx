// Refs: applied directly, or tested and assigned.
declare const holder: { el?: HTMLElement; list: HTMLElement[] }, getRef: () => any, key: string;
let el!: HTMLDivElement;
const constRef = (e: HTMLElement) => {};
export const variable = <div ref={el} />;
export const nonNull = <div ref={el!} />;
export const cast = <div ref={el as any} />;
export const constant = <div ref={constRef} />;
export const arrow = <div ref={(e) => (el = e)} />;
export const array = <div ref={[constRef, (e) => {}]} />;
export const member = <div ref={holder.el} />;
export const computed = <div ref={holder.list[0]} />;
export const call = <div ref={getRef()} />;
export const twoRefs = <div ref={el} ref={constRef} />;
export const withOthers = <div ref={el} title={getRef()} onClick={constRef} />;
export const nested = <div><span ref={el} /></div>;
