// `this` inside `@for` and `@if` bodies, in a class method and in an arrow.
export class Widget {
  name = "w";
  render(items) {
    return @for (const item of items) { <li title={this.name}>{item}</li> };
  }
  show(ready) {
    const arrow = () => @if (ready) { <b>{this.name}</b> };
    return arrow();
  }
}
