// A `this` capture at the top of a function in a statement root's value: the splicer walks the
// built value again, and the capture is placed once.
export class W {
  nested() {
    return <Comp f={function () { return <b title={this.x} />; }} />;
  }
  declared() {
    const c = <Comp f={function () { return <b title={this.y} />; }} />;
    return c;
  }
}
export const v = <div make={function () { return <b title={this.x} />; }} />;
