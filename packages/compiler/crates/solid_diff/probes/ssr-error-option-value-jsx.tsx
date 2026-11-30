// JSX in an `<option>`'s `value` under a bound `<select>`: the server reads the value again to
// mark the selected option, which would render the JSX twice. A compile error in SSR
// (`solid/option-value-jsx`); the DOM sets the property once.
export const a = <select value={v}><option value={<b />}>x</option></select>;
