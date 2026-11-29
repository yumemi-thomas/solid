// Hoisting order with an exported first component, a default export, and functions that are
// not components (async, generator, two parameters, lowercase, unnamed, overloads).
import { helper } from "./helper";

const before = helper();

export function First(props: { a: number }) {
  return <div>{props.a}</div>;
}

function Second() {
  return <Third />;
}

async function Loading() {
  return <div />;
}

function* Steps() {
  yield <div />;
}

function Pair(a, b) {
  return <div>{a}{b}</div>;
}

function lower() {
  return <div />;
}

export function Overloaded(): JSX.Element;
export function Overloaded(props?: { x: number }) {
  return <div>{props?.x}</div>;
}

declare function Ambient(): JSX.Element;

export default function Third({ children, ...rest }: any = {}) {
  return <section {...rest}>{children}</section>;
}

function Rest(...args) {
  return <div>{args.length}</div>;
}
