// Where an expression position's temps are declared: Babel's `Scope.push` targets.
declare const a: any, list: any[], use: (...args: any[]) => void;
export default <p>{a}</p>;
use(<p>{a}</p>, <i>{a}</i>);
function inFunction() {
  use(<p>{a}</p>);
  if (a) {
    use(<b>{a}</b>);
  }
  for (const x of list) use(<li>{x}</li>);
  for (let i = 0; i < 2; i++) {
    use(<li>{i}</li>);
  }
  for (const y of [<p>{a}</p>]) use(y);
  while (a) use(<u>{a}</u>);
  do use(<u>{a}</u>); while (a);
  switch (a) {
    case 1:
      use(<em>{a}</em>);
      break;
    default: {
      use(<em>{a}</em>);
    }
  }
  try {
    use(<p>{a}</p>);
  } catch (e) {
    use(<p>{e}</p>);
  }
  label: use(<p>{a}</p>);
}
const arrow = () => <p>{a}</p>;
const arrowBlock = () => {
  use(<p>{a}</p>);
};
const called = (() => <p>{a}</p>)();
const calledWith = ((x) => <p>{x}</p>)(1);
const calledFunction = (function () {
  return use(<p>{a}</p>);
})();
const params = (x = <p>{a}</p>) => x;
function paramsFunction(x = <p>{a}</p>) {
  return x;
}
class Fields {
  field = <p>{a}</p>;
  arrow = () => <p>{a}</p>;
  arrowValue = () => use(<p>{a}</p>);
  plainArrow = () => a;
  static {
    use(<p>{a}</p>);
  }
  method() {
    use(<p>{a}</p>);
  }
}
const object = { get x() { return use(<p>{a}</p>); } };
