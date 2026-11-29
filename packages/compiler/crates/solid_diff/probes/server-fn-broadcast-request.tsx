import { broadcast, getRequestEvent } from "@solidjs/web";
import { broadcast as runtimeBroadcast } from "@solidjs/web/server-functions";
export const leak = runtimeBroadcast(async () => {
  "use server";
  return getRequestEvent()?.locals;
});
