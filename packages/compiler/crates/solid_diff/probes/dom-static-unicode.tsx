// Non-ASCII content before and inside the roots moves every source-map column.
const naïve = "çà";
export const node = <p title="ñ">{naïve} — 🚀</p>;
