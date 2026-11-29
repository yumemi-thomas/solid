// Nested roots' temps where Babel's Scope.push puts them: a group's arrow made a block, a switch's
// function, a loop body made a block, a class method under its capture.
declare const x: any, y: any, z: any, list: any;
export function grouped() {
  return <div a={x()} b={y() ? <i>{z}</i> : "1"}>text</div>;
}
export function switched(k: any) {
  return list.map((i: any) => {
    switch (k) {
      case 1:
        return <li>{i}</li>;
      default:
        return [<b>{i}</b>];
    }
  });
}
export class M {
  r(this: any) {
    const v = <div>{this.a() && <p>{this.b}</p>}</div>;
    return v;
  }
  a: any;
  b: any;
}
export function loops() {
  for (const i of list) foo(<i>{i}</i>, [<b>{x()}</b>]);
}
declare const foo: any;
