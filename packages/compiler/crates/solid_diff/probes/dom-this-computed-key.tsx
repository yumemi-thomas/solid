// A function in a computed method key is a function like any other (legacy's walk gave it the
// class-method mark; refused until batch 5).
export class A {
  [(() => "m")()]() {
    return <div>{this.x}</div>;
  }
}
