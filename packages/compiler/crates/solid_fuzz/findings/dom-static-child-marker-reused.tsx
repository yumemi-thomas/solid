// solid-fuzz finding (seed 0x1, iterations 992, 4328, 5792, 11738, 11760): jsx/dom and every
// DOM task.
// Dynamic children around one that folds to static text (`{`${x}`}` with a const `x`, or a
// const `""` under `<script>`): legacy leaves the first insert's marker undeclared
// (`_$insert(_el$, …, _el$2)` with no `var _el$2`) and, when a later nested root walks to an
// element, gives that element the same number (`var _el$3 = _el$6.firstChild`). The rebuild
// numbers the nested element fresh (`_el$7`). Both reference an undeclared marker; the rebuild
// should refuse the module (or match legacy's numbering). The children must stay on one line.
const x = 1;
// prettier-ignore
export const v = (props) => (
  <div>
    <svg>{props.a}{`${x}`}{props.b}</svg>
    {<span {...props}><i title={props.c} /></span>}
  </div>
);
