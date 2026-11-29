// Comment placement in signatures: leading, trailing, inline, argument, JSX, nested runs.
/** Leading doc comment on the statement, not the component. */
export const A = /* one */ /* two */ (props) => {
  // a
  /* b */ // c
  /* d */ first(/* inside */ x, y /* after y */, z /* after z */); /* tail */ // line tail
  const v = /* init */ 1; /* t1 */ /* t2 */
  if (v) {
    // in block
    second();
  } // after block
  return (
    // before jsx
    <div>
      {/* empty container */}
      {/* first */ /* second */}
      {
        // line inside
        props.x
      }
      {call(a /* arg */)}
    </div>
  );
};

/* before function */ function B() {
  "use strict"; // directive tail
  /* lead */ return /* arg */ 1;
}

const C = () =>
  // line before body
  value;

const D = () => /* block before body */ value;

export const E = () => {
  const x = {
    // in object
    a: 1, // after a
    /* before b */ b: 2,
  };
  switch (x) {
    // before case
    case 1: // after case
      break;
  }
  return [/* in array */ 1, 2];
};
