// `hoistProps`: a props object with a getter inside a function becomes a shared shape; one
// keeps its literal when a body closes over a binding that may change, is declared after the
// site, writes, reads its receiver or a private name.
declare const Comp: any, Other: any, Base: any, list: any;
declare function sig(): any;
declare function getRef(): any;
export const moduleLevel = <Comp a={sig()} />;
export function Captures(props: any) {
  const label = props.label;
  return <Comp a={label + sig()} b="s" c={props.c} {...props} d={label} />;
}
export function Mutated() {
  let n = 0;
  n++;
  return <Comp a={n + sig()} />;
}
export function DeclaredAfter() {
  const el = <Comp a={late + sig()} />;
  const late = 1;
  return el;
}
export function Inside() {
  const self = <Comp a={self} b={sig()} />;
  return self;
}
export function Writes() {
  let v: any;
  return <Comp a={(v = sig())} />;
}
export function Receiver() {
  return [<Comp a={arguments[0]} />, <Comp a={sig(function (this: any) { return this; })} />];
}
export class Private {
  #p = 1;
  render() {
    return <Comp a={this.#p + sig()} />;
  }
}
export class Super extends Base {
  render() {
    return <Comp a={super.x()} />;
  }
}
export function Target() {
  return <Comp a={new.target} />;
}
export function Nested(props: any) {
  return (
    <Comp a={props.a}>
      <Other b={props.b}>
        <i>{props.c}</i>
      </Other>
      {() => <Other b={props.d} />}
    </Comp>
  );
}
export function Temps(props: any) {
  return (
    <Comp>
      <div>{props.x}</div>
      <span ref={props.r}>{props.y}</span>
    </Comp>
  );
}
export function Refs() {
  let el: any;
  return [<Comp ref={el} a={sig()} />, <Comp ref={getRef()} a={sig()} />];
}
export function Dropped() {
  let count = 0;
  return (
    <div onClick={() => count++}>
      <Comp a={count + sig()} />
    </div>
  );
}
export function Hoisted() {
  return <Comp a={helper() + sig()} />;
  function helper() {
    return 1;
  }
}
export function Called() {
  return ((x: any) => <Comp><b>{x()}</b></Comp>)();
}
export function Callee(props: any) {
  const Item = props.item;
  return <Comp>{list.map((i: any) => <Item v={i} w={sig()} />)}</Comp>;
}
export class Fields {
  y: any;
  x = <Comp a={this.y()} />;
  render() {
    return <Comp a={this.y()} />;
  }
}
export const wrapped = <Comp>{<Other a={this.y()} />}</Comp>;
export function Keys(props: any) {
  return <Comp children={props.a}>{props.b}</Comp>;
}
