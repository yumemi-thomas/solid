// Every site a static root can sit in, with and without setup code.
const plain = <div>plain</div>;
const a = 1, b = <div>after a</div>, c = 2;
const d = 1, e = <my-element>setup</my-element>, f = 3;
let g = <my-element>first</my-element>, h = 2, i = <my-other>second</my-other>;
export const j = 1, k = <my-element>exported</my-element>;
export default <div>default</div>;
var cast = <div>cast</div> as unknown as HTMLElement;
var satisfied = <span>satisfied</span> satisfies unknown;

function returns() {
  return <section>returned</section>;
}
function returnsSetup() {
  return <my-element>returned</my-element>;
}
function conditional(flag: boolean) {
  if (flag) return <my-element>bare if</my-element>;
  return flag ? <b>yes</b> : <i>no</i>;
}
const arrow = () => <div>arrow</div>;
const arrowSetup = () => <my-element>arrow</my-element>;
const nested = () => {
  const inner = <p>inner</p>;
  const innerSetup = <my-element>inner</my-element>;
  return [inner, innerSetup, () => <p>deep</p>];
};
call(<div>argument</div>, <my-element>argument</my-element>);
const object = { key: <div>value</div>, setup: <my-element>value</my-element> };
const array = [<li>one</li>, <li>two</li>];
function defaults(node = <div>default param</div>) {
  return node;
}
class Fields {
  field = <div>field</div>;
  setup = <my-element>field</my-element>;
  arrow = () => <div>arrow field</div>;
  arrowSetup = () => <my-element>arrow field</my-element>;
  static stat = <div>static</div>;
  block = () => {
    return <div>block arrow</div>;
  };
  method() {
    return <div>method</div>;
  }
  get getter() {
    return <my-element>getter</my-element>;
  }
  static {
    const inBlock = <div>static block</div>;
  }
}
switch (plain) {
  case 1:
    const inCase = <div>case</div>;
    break;
  default:
    use(<my-element>default</my-element>);
}
for (const item of [<p>loop head</p>]) {
  use(item, <p>loop body</p>);
}
label: {
  use(<p>labeled</p>);
}
try {
  use(<p>try</p>);
} catch (error) {
  use(<my-element>catch</my-element>);
} finally {
  use(<p>finally</p>);
}
namespace Space {
  export const inside = <div>namespace</div>;
}
