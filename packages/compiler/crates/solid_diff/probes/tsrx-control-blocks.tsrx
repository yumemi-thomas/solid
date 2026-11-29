// Code blocks as a body, as an expression and as a child; text renders.
export function Card(props) @{
  const label = props.label.toUpperCase();
  <section>
    @{
      const inner = label + "!";
      <strong>{inner}</strong>
    }
    plain text next to {label}
    <i>after</i>
  </section>
}

export const value = @{
  const n = 1;
  <b>{n}</b>
};

export function Several() @{
  <>
    <p>one</p>
    <p>two</p>
  </>
}

export function TextOnly() @{
  <>bare text</>
}

export function Whitespace() @{
  <span>   </span>
}
