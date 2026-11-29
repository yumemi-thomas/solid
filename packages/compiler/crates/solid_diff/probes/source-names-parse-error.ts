// Mentions solid-js and does not parse: both report the same error.
import { createSignal } from "solid-js";
const [count] = createSignal(0;
