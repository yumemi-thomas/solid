// A server function only it references: removal takes it, then the generated import.
import { onlyHere } from "./server-only";

const poll = async () => {
  "use server";
  return poll() ?? onlyHere;
};

async function recurse(n: number) {
  "use server";
  return n ? recurse(n - 1) : onlyHere;
}
