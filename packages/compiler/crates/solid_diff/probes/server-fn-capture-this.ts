function outer() {
  return async () => {
    "use server";
    return this;
  };
}
