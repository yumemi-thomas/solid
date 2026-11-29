// No eligible call: the input must come back unprinted, comments and spacing included.
import { lazy } from "./not-solid";
const   A = lazy(() => import("./a")) ; // spacing kept
