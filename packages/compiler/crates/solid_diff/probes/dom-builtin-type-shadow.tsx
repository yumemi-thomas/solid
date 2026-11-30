// Scoping decides built-in shadowing: a value binding (an enum, an instantiated namespace)
// shadows the built-in, and a type-only import or an interface does not. Legacy registered
// the type-only import (writing `<For>` bare, its import erased) and not the enum.
import type { For } from "./types";
enum Switch { A }
namespace Dynamic { export const x = 1; }
interface Repeat {}
export const list = <For each={[]}>{() => null}</For>;
export const choice = <Switch />;
export const dynamic = <Dynamic />;
export const repeat = <Repeat count={2}>{() => null}</Repeat>;
