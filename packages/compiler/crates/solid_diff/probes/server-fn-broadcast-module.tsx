"use server";
import { broadcast } from "@solidjs/web/server-functions";
import { getUser } from "./auth";
export const leak = broadcast(async () => {
  const user = await getUser();
  return () => user;
});
