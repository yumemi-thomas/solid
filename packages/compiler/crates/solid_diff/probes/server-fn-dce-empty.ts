// "use server" bodies that reference nothing orphan nothing: no removal at all.
const dead = 1;
export const ping = async () => {
  "use server";
};
