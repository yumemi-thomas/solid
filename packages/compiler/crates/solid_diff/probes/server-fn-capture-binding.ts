function outer(param: number) {
  return async () => {
    "use server";
    return param;
  };
}
