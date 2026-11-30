// A class inside a root (batch 5, C5d): its property values, arrow fields and methods hold roots
// of their own, laid out in source order after the root holding the class. `this` in them is
// the instance.
import { store } from "./s";

export const view = (
  <main>
    {((o) => [o.field, o.arrow(), o.method()])(
      new (class {
        label = "k";
        field = <b title={this.label}>{store.a}</b>;
        arrow = () => <i onClick={() => (store.clicked = this.label)}>{this.label}</i>;
        method() {
          return <u>{this.label}{store.b}</u>;
        }
      })(),
    )}
    <p>{store.c}</p>
  </main>
);
export const both = (
  <Wrap
    render={class {
      head = <h1>{store.d}</h1>;
      static tail = () => <h2>{store.e}</h2>;
    }}
  />
);
export const after = <footer>{store.f}</footer>;
