/*! authored license */
// A leading-file comment, a license, annotations, and comments on keys and setup.
export function F(items) @{
  // authored setup
  const local = /* @__PURE__ */ factory();
  @for (const item of items; key (/* authored key */ item.id)) {
    <div>{local}</div>
  }
}
/* @__NO_SIDE_EFFECTS__ */
function helper() { return 1; }
// authored tail
export const result = /* #__PURE__ */ helper();
