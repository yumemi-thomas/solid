/* @refresh reload */
// @refresh skip comes second and loses.
import { render } from "@solidjs/web";

const _$$decline = 1;
export const App = () => <div>{_$$decline}</div>;
render(() => <App />, document.body);
function Inner() {
  render(() => <App />, el);
}
