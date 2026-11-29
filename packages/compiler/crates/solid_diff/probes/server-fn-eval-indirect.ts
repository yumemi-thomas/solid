// An indirect eval is not a direct eval.
import { secret } from "./server-only";

export const run = async () => {
  "use server";
  return secret;
};
export const indirect = (0, eval)("1") ?? globalThis.eval("1");
