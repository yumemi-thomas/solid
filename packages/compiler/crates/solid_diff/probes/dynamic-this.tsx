// Dynamic mode: `this` captures across both layouts.
export class A {
  render() {
    return (
      <div onClick={() => this.go()}>
        <Comp>
          <mesh scale={this.scale} />
        </Comp>
      </div>
    );
  }
  other() {
    return <view title={this.t}>{<div>{this.x}</div>}</view>;
  }
}
