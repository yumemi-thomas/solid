// A direct eval inside an extracted function goes with it: removal still runs.
import { secret } from "./server-only";

export const run = async (code: string) => {
  "use server";
  return eval(code) ?? secret;
};
