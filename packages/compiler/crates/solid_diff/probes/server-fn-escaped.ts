// The directive written with an escape still marks the function ("use server" by value), but
// the capture check is gated on the literal text and skips this file.
function outer() {
  const local = 1;
  return async () => {
    "use\x20server";
    return local;
  };
}
