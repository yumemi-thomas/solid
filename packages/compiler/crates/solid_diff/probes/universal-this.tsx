// `this` captures, and a nested root's own `this` tag (inventory §1 item 4).
export class Widget {
  Row: any;
  render() {
    return <view a={this.a}>{this.items}</view>;
  }
  nested() {
    return (
      <view
        make={function () {
          return <this.Row />;
        }}
      />
    );
  }
}
