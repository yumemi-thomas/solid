// Static values: which binding a name in a root sees, at the point the transform reaches it.
const label = "module";
const count = 3;
const flag = true;
const off = false;
const joined = label + "-" + count;
let changed = "before";
changed = "after";
const later = () => <p>{afterwards}</p>;
const afterwards = "declared after use";

export const consts = <p title={label} data-count={count} hidden={flag} draggable={off}>{label} {count} {joined}</p>;
export const reassigned = <p>{"x"}</p>;
export const folding = <div class={`a ${label}`} id={flag ? "yes" : "no"} tabindex={count * 2} data-x={undefined ?? "fallback"}>{typeof label}</div>;

function shadowed(label: string) {
  return <p>{"param shadows"}</p>;
}
function local() {
  const label = "local";
  const inner = <p title={label}>{label}</p>;
  return inner;
}
function sameStatement() {
  const value = "same", node = <p title={"x"}>static</p>;
  return node;
}
function hoisted() {
  {
    var fromBlock = "block var";
  }
  return <p>{fromBlock}</p>;
}
function lexicalBlock() {
  {
    const gone = "gone";
  }
  return <p>{"after block"}</p>;
}
function redeclared() {
  var twice = "first";
  var twice = "second";
  return <p>{twice}</p>;
}
function caseScoped(kind: number) {
  switch (kind) {
    case 1:
      const caseValue = "case";
      return <p>{caseValue}</p>;
  }
  return null;
}
function loopHead() {
  for (const count of [1, 2]) {
    use(<p>{"loop"}</p>);
  }
}
export const booleans = <input disabled={!flag} readonly={!!flag} />;
export const options = <select><option value="a" selected>A</option><option value={count}>three</option></select>;
export const inputs = <input type="text" value="initial" />;
export const defaults = <input type="checkbox" defaultChecked />;
