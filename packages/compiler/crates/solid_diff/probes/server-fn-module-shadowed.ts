"use server";
// A later declaration of the same name replaces the hoisted function in the trace.
export function shadowed() {}
var shadowed = async () => 1;
