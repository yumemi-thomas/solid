// A bare `this` as a ref: legacy reads the `_self$` its pre-pass writes as a binding.
export function f() {
  return <div ref={this} />;
}
