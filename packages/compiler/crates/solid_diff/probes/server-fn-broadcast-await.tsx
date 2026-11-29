import { broadcast } from "@solidjs/web/server-functions";
import { load } from "./data";
export const leak = broadcast(async (room: string) => {
  "use server";
  return load(await room);
});
