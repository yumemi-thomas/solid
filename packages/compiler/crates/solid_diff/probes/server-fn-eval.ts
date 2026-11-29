// A direct eval outside the extracted functions blocks removal (a warning in dev).
import { secret } from "./server-only";

export const run = async () => {
  "use server";
  return secret;
};

export function evaluate(code: string) {
  return eval(code);
}
