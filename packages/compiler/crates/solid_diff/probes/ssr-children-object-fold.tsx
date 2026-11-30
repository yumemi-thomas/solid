// solid-fuzz finding (seed 0x5eed, iteration 174243): legacy's server transform folds a
// `children` object's confident values in place, nested ones too; the rebuild writes it as is.
const W = 1;
export const p = <v children={{ a: { b: { c: W * 2 }, d: "" } }} />;
