"use strict";
"use server";
// Every export of a "use server" module is a server function.
import { db } from "./db";
import { withValidation } from "./validation";

const helper = () => db.count;
export const list = async () => helper();
export const validated = withValidation(schema, async (x: number) => x) as unknown as () => void;
const inner = async function innerName() {};
const alias = inner;
const alias2 = alias;
export { alias2 as renamed, alias2 as "string name", inner };
export async function load(id: string): Promise<string> {
  return db.load(id);
}
export async function load2() {}
const same1 = function same() {};
const same2 = function same() {};
export { same1, same2 };
export type Shape = { x: number };
export interface Api {}
export declare const ambient: number;
export type { Shape as ShapeAlias };
export default async () => db.count;
