// A statement root's setup is placed when its statement is done; a component's output beside it
// holds functions legacy's walk enters first, which took it. Now before the statement.
declare const Comp: any, x: any;
declare function y(): any;
export function beside() {
  const a = <div>{x}</div>, b = <Comp a={y()} />;
  return [a, b];
}
