// A `var` stays in its namespace body (legacy let it escape and folded it): `escapes` is read.
namespace Space {
  var escapes = "namespace var";
}
export const escaped = <p>{escapes}</p>;
