// solid-fuzz seed 0x5eed, iteration 1115 (shrunk): JSX in a declaration pattern compiles; SSR
// declares the next declarator's temps where the module reads them (legacy declared them in the
// default's arrow). An intended difference: batch 5, C5a (dom-declaration-pattern-jsx.tsx).
export const[d=<u>{s.c}</u>]=s,l=<s>{s}</s>
