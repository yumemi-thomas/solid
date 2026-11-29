import { broadcast } from "@solidjs/web/server-functions";
import { getUser, watch } from "./auth";
export const leak = broadcast(async (room: string) => {
  "use server";
  const user = await getUser();
  return watch(user.id);
});
