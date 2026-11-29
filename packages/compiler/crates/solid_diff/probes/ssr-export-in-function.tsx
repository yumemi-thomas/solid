// solid-fuzz finding (seed 0xa, iteration 72133): an `export` inside a function (not JavaScript,
// but parsed). Refused, as an `import` there is.
export function f() {
  export class {
    g = <p>{this.c}</p>;
  }
}
