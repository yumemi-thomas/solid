// Issue 07: two fragment class arrows capturing `this`, then a method. Each arrow declares its
// own capture; legacy declared both in the method, and both arrows threw a ReferenceError.
export class A {
  one = () => <><b>{this.a}</b><i /></>;
  two = () => <><u>{this.b}</u><i /></>;
  three() { return <p>{this.c}</p>; }
}
