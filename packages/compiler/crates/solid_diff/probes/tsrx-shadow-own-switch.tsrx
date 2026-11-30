// Issue 09, form 2: a `Switch` prop that `A`'s own `@switch` uses (it is in scope there), and a
// `@switch` in `B`, which must import the built-in.
export function A({ Switch, mode }) @{
  <div>
    @switch (mode) {
      @case "a": { <p>a</p> }
      @default: { <p>other</p> }
    }
  </div>
}

export function B({ mode }) @{
  <div>
    @switch (mode) {
      @case "a": { <p>a</p> }
      @default: { <p>other</p> }
    }
  </div>
}
