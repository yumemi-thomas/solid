// A nested root's own `this` tag: captured when the universal transform lowers the root inline
// (a static value or a hole), kept in a deferred position; `this` in class properties.
import { store } from "./s";

export class Tags {
  Row: any;
  inline() {
    return <view make={function () { return <this.ui.Row a={this.a} />; }}>{this.b}</view>;
  }
  deferred() {
    return <view make={store.ok && function () { return <this.Row />; }} />;
  }
  hole() {
    return <view>{[function () { return <this />; }]}</view>;
  }
}
export class Fields {
  view = <view a={this.a}>{<text>{this.b}</text>}</view>;
  arrow = () => <view a={this.a} b={<i c={this.c} />} />;
  block = () => {
    return <view>{this.items}</view>;
  };
}
