import { broadcast } from "@solidjs/web/server-functions";
import { getUser } from "./auth";
export const leak = broadcast(async (room: string) => {
  "use server";
  const user = await getUser();
  function label() {
    return user.name;
  }
  return () => <p>{label()}</p>;
});
