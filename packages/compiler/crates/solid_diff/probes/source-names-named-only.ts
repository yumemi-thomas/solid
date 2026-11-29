// Every call already carries a name: with locations off nothing changes, with them each gains `loc`.
import { createSignal, createMemo } from "@solidjs/signals";
const [count] = createSignal(0, { name: "count" });
const doubled = createMemo(() => count() * 2, { name: "doubled", loc: "x:1:1" });
