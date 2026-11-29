// Client builds drop what only the extracted functions used, and what that frees in turn.
import { secret, unused as untouched } from "./server-only";
import defaultSecret from "./default-secret";
import * as ns from "./namespace-secret";
import { type Row, kept } from "./types";
import type { OnlyType } from "./only-types";
import { mixed, type Mixed } from "./mixed";
import {} from "./side-effect";
import "./bare";

const key = secret + "-key";
const derived = key.toUpperCase();
const chained = { value: derived };
let reassigned = chained;
reassigned = { value: "later" };
var redeclared = 1;
var redeclared = 2;

const { a, b: renamed, c = defaultSecret, ...restObject } = ns.pick();
const [first, , third = mixed, ...restArray] = ns.list();
const [onlyHole, kept2] = ns.list();
const { kept3, dropped } = ns.pick();

class Helper {
  static run(input: Row) {
    return input;
  }
}

function helperFunction(x: number): Mixed {
  return helperFunction(x - 1);
}

function selfOnly() {
  return selfOnly;
}

if (kept) var inIf = secret;
else var inElse = secret;
while (false) var inWhile = secret;
do var inDo = secret; while (false);
for (var inFor = secret; false; ) {}
for (const [x, y] of ns.pairs()) {}
for (const { p, q } in ns.pick()) {}
for (const single of ns.list()) {}
labeled: var inLabel = secret;
switch (kept) {
  case 1:
    var inSwitch = secret;
}

export const read = async (row: Row): Promise<OnlyType> => {
  "use server";
  return [
    chained, redeclared, a, renamed, c, restObject, first, third, restArray, onlyHole,
    dropped, Helper.run(row), helperFunction(1), selfOnly, inIf, inElse, inWhile, inDo,
    inFor, inLabel, inSwitch, kept2, kept3,
  ] as unknown as OnlyType;
};

export const exportedHelper = derived;
const preexistingDead = 1;
console.log(untouched, kept);
