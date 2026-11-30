// solid-fuzz seed 0x5eed, iteration 1165 (shrunk): a bare `this` component ref; legacy assigned its
// `_self$`. An intended difference: docs/simplification.md step 7.
export function g() { return <A ref={this} />; }
