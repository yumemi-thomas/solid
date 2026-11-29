// CRLF lines.
function outer(param) {
  return async () => {
    "use server";
    return param;
  };
}
