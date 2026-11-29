import { broadcast, respond, getRequestEvent } from "@solidjs/web/server-functions";
import { broadcast as shared } from "@solidjs/web/server-functions";
import { getUser } from "./auth";

// Valid: the answer reads only its arguments, its own locals and module scope.
export const ok = broadcast(async (room: string) => {
  "use server";
  const user = await getUser();
  if (!user) return null;
  return () => <p>{room}</p>;
});

export const okLocal = shared(async (room: string) => {
  "use server";
  function Render() {
    const own = room.length;
    return <p>{own}</p>;
  }
  return Render;
});

export const okRespond = broadcast(async (room: string) => {
  "use server";
  const user = await getUser();
  return respond(room.toUpperCase(), { headers: { user: String(user) } });
});

export const okGenerator = broadcast(async function* (room: string) {
  "use server";
  const user = await getUser();
  yield user;
});

const declared = async (room: string) => {
  "use server";
  return () => <p>{room}</p>;
};
export const okDeclared = broadcast(declared);
