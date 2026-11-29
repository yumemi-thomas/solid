// A function in a computed method key takes the class-method mark in legacy.
export class A {
  [(() => "m")()]() {
    return <div>{this.x}</div>;
  }
}
