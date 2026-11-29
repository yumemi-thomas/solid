// `this` captures: before a class method's statement, at a function's top (the bare temps above
// it, except in a class property arrow), around a root with no function (a statement root's
// temps then taken by the capture's arrow, at its top).
declare const y: any, z: any, foo: any, Comp: any;
export const a = <div title={this.x}>{y()}</div>;
// The nested root lowered in the capture's arrow declares its temps there.
export const c = <div title={this.x}>{<i>{z}</i>}</div>;
export const b = foo(<div title={this.x}>{y()}</div>);
export function f(this: any) {
  return <div title={this.x}>{y()}{z() && <b>{this.q}</b>}</div>;
}
export function g(this: any) {
  const v = <Comp a={this.x} />;
  return v;
}
export class K {
  m() {
    const v = <div title={this.x}>{y()}</div>;
    return v;
  }
  n() {
    return [<i>{this.a()}</i>];
  }
  f = () => <p>{this.b()}</p>;
  g = <p>{this.c}</p>;
  x: any;
  a: any;
  b: any;
  c: any;
}
export const h = () => <div>{this.k()}</div>;
