import { createContext as makeContext, createSignal } from "solid-js";
import type { createContext as typeOnly } from "solid-js";
import { type createContext as inlineType } from "solid-js";
import * as solid from "solid-js";
import * as web from "solid-js/web";
import createContextDefault from "solid-js";
import { createContext as fromElsewhere } from "./context";

export const Theme = makeContext("light");
const Typed = makeContext<number>(1) as unknown as Ctx;
const Namespaced = solid.createContext();
const FromWeb = web.createContext!();
const { Provider } = makeContext();
const NotTyped = typeOnly();
const NotInline = inlineType();
const NotDefault = createContextDefault();
const NotOurs = fromElsewhere();
const Counter = createSignal(0);
let Later;
