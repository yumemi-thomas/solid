// Under a `<select>` without a `value`, the server does not mark options, so it reads an
// option's value once: JSX in it compiles, as in every mode.
export const a = <select><option value={<b />}>x</option><option>{<i />}</option></select>;
