// Legacy lets a `var` escape a namespace body; scoping does not, so the module falls back.
namespace Space {
  var escapes = "namespace var";
}
export const escaped = <p>{escapes}</p>;
