// A bare `this` as a component ref, a handler, a bound handler and a class method's ref: the
// captured value, never assigned (legacy read its `_self$` as a binding).
export function g() {
  return <A ref={this} />;
}
export function h() {
  return <p onClick={this}>x</p>;
}
export function i() {
  return <p onClick={[this, 1]} onMouseDown={this as any}>x</p>;
}
export class K {
  m() {
    return <div ref={this} onInput={this} />;
  }
}
