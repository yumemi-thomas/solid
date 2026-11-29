// Declaration merging keeps the function form (solid-refresh#76): value siblings and writes
// suppress the wrap; type-only and ambient siblings do not.
export function WithEnum() {
  return <div />;
}
export enum WithEnum {
  A,
}

function WithClass() {
  return <div />;
}
class WithClass {}

function WithVar() {
  return <div />;
}
var WithVar;

function WithPattern() {
  return <div />;
}
const { WithPattern: renamed, ...WithPatternRest } = source;
const [WithPatternRest2 = 1, , ...WithPatternTail] = list;
function WithPatternTail() {
  return <div />;
}

function Written() {
  return <div />;
}
Written = wrap(Written);

function WithInterface() {
  return <div />;
}
interface WithInterface {
  x: number;
}

function WithType() {
  return <div />;
}
type WithType = number;

function WithDeclare() {
  return <div />;
}
declare const WithDeclare: number;
declare namespace WithDeclare {}
declare class WithDeclare {}
declare enum WithDeclare {}

export default function WithDefault() {
  return <div />;
}
namespace WithDefault {
  export const x = 1;
}

function WithNamespace() {
  return <div />;
}
module WithNamespace {}
