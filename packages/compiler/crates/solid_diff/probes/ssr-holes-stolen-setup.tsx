// A statement root's temps are placed when the statement is done; a function body legacy's walk
// enters first (a later declarator's) takes them, declaring them where the root cannot read
// them. The temps now go before the statement (simplification step 16).
declare const x: any, foo: () => void;
export function later() {
  const a = <div>{x}</div>, b = () => { foo(); };
  return [a, b];
}
