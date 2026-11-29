// A marked declaration nested in a function is validated, then extracted.
function outer() {
  const local = 1;
  async function inner() {
    "use server";
    return local;
  }
  return inner;
}
