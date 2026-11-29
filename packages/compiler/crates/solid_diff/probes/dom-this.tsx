// `this` in roots, captured as `_self$` where legacy places it: before the statement in a class
// method, at the top of a function or arrow, around a top-level root, in class fields.
declare const Comp: any, list: any[], save: (x: any) => void;
export const top = <div title={this.title}>{this.text}</div>;
export const topComponent = <Comp value={this.value} />;
<p>{this.statement}</p>;
export function plain() {
  const a = <div>{this.a}</div>;
  return <span title={this.b}>{this.c}</span>;
}
export const arrow = () => <div>{this.arrow}</div>;
export const arrowBlock = () => {
  return <div onClick={() => save(this)}>{this.x}</div>;
};
export function nestedFunctions() {
  return list.map(function (item) {
    return <li title={this.label}>{item}</li>;
  });
}
export function arrowsInside() {
  return <ul>{list.map((item) => <li>{this.label}{item}</li>)}</ul>;
}
export function tags() {
  return <Comp render={<this.Row />}><this.Cell value={this.v} /></Comp>;
}
export const objectMethod = {
  render() {
    return <div>{this.object}</div>;
  },
};
export class Widget {
  field = <div>{this.field}</div>;
  fieldComponent = <this.Inner value={this.v} />;
  arrowField = () => <div>{this.arrowField}</div>;
  arrowComponent = () => <this.Inner value={this.v} />;
  functionField = function () {
    return <div>{this.functionField}</div>;
  };
  constructor() {
    <div>{this.constructed}</div>;
  }
  get getter() {
    return <div>{this.getter}</div>;
  }
  set setter(v) {
    <div>{this.setter}</div>;
  }
  method() {
    const a = <div>{this.a}</div>;
    if (a) {
      return <span>{this.inBlock}</span>;
    }
    return <p>{this.b}</p>;
  }
  #privateMethod() {
    return <div>{this.private}</div>;
  }
  arrowInMethod() {
    return list.map((x) => <i>{this.i}{x}</i>);
  }
  rootTag() {
    return <this.Comp />;
  }
}
