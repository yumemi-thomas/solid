import { broadcast } from "@solidjs/web/server-functions";
export const leak = broadcast(async (room: string) => {
  "use server";
  room = room.trim();
  return () => <p>{room}</p>;
});
