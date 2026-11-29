function outer() {
  return async () => {
    "use server";
    return arguments[0];
  };
}
