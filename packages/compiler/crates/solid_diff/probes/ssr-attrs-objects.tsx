// `style` and `class` objects: properties folded, escaped and serialized.
declare const a: any, b: any, k: string, s: () => string;
const px = 4;
export const style = <div style={{ color: a }} />;
export const styles = <div style={{ color: a, "margin-top": `${px}px`, width: 10 }} />;
export const styleDynamic = <div style={{ color: s(), top: "<1>" }} />;
export const styleComputed = <div style={{ [k]: a, ["x" + k]: "y" }} />;
export const styleEmpty = <div style={{}} />;
export const styleSpread = <div style={{ ...a, color: px + 1 }} />;
export const styleNumeric = <div style={{ 1: a }} />;
export const classStatic = <div class={{ a: true, b: false, "c<d": true }} />;
export const classOne = <div class={{ active: a }} />;
export const classMixed = <div class={{ x: true, active: s(), "y&z": b, z: true }} />;
export const classComputed = <div class={{ [k]: true, [s()]: a }} />;
export const classSpread = <div class={{ ...a, b: true }} />;
export const classFolded = <div class={{ a: px > 2, b: px < 2, c: px }} />;
export const other = <div data-o={{ a: px * 2, b }} />;
