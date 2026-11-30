// A bare `this` as a ref: a callable ref (legacy read its `_self$` as a binding and assigned it).
export function f() {
  return <div ref={this} />;
}
