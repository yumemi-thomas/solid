const title = "T";
export function A(props: { n: number }) {
  const local = "L";
  return (
    <div>
      {props.n && <span title={title}>{local}{title}</span>}
      {[1, 2].map((n) => <i data-n={n}>{local}</i>)}
      <button onClick={() => <b onClick={handle}>{later}</b>}>{local}</button>
    </div>
  );
}
function handle() {}
const later = "Z";
