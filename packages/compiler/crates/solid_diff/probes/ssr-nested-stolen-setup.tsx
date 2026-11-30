// A getter's statement root writes a function in place, whose body legacy's walk enters before
// the root's temps are placed. The temps now go before the statement.
declare const Comp: any, x: any, f: any;
export function getter() {
  return <Comp a={<div title={() => { f(); }}>{x}</div>} />;
}
