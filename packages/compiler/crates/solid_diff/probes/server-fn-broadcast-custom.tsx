// `broadcast` from a module that is only the runtime when an integration says so
// (the custom-runtime task points the imports at "./runtime").
import { broadcast } from "./runtime";
import { getUser } from "./auth";
export const leak = broadcast(async () => {
  "use server";
  const user = await getUser();
  return () => user;
});
