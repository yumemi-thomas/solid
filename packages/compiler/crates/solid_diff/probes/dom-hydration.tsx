// Hydratable output: marker pairs, owner scopes, adopted roots, `getNextMatch`, replayed events,
// properties written through the runtime, and the walks dev output checks.
import { createSignal, Show } from "solid-js";

const [count, setCount] = createSignal(0);
const label = "x";

export function Markers(props: { a: string; b: string; items: string[] }) {
  return (
    <div>
      <span>before {count()} after</span>
      {props.a}
      <b>{props.b}</b>
      {props.a}
      {props.b}
      text
      <Child value={count()} />
      <i>tail</i>
      {label}
    </div>
  );
}

export const Lone = () => <p>{count()}</p>;
export const LoneComponent = () => (
  <section>
    <Child />
  </section>
);
export const Mixed = (props: { x: number }) => (
  <ul>
    <li>one</li>
    {props.x}
    <li class={props.x > 1 ? "a" : "b"}>two</li>
    <li>three</li>
  </ul>
);

export function Scopes(props: { a: number; b: number; f: () => string; c: boolean; list: string[] }) {
  const fn = () => "x";
  return (
    <div>
      {count()}
      {props.f()}
      {(() => count())()}
      {(function () {
        return count();
      })()}
      {props.a + props.b}
      {`${props.a}`}
      {-props.a}
      {props.c ? props.a : props.b}
      {props.c ? "yes" : "no"}
      {props.c && <b>x</b>}
      {props.c ? 1 : count()}
      {() => props.a}
      {(() => props.a) as () => number}
      {fn}
      {props.list.map((item) => (
        <li>{item}</li>
      ))}
      {[props.a, props.b]}
      {[1, 2]}
      {(props.a, props.f())}
      {(props.a = props.b)}
      {props.a!}
      {...props.list}
      {...[1, 2]}
    </div>
  );
}

export const ShowHoles = (props: { on: boolean; n: number }) => (
  <div>
    <Show when={props.on}>
      <b>on</b>
    </Show>
    <Show when={props.on} fallback={props.n + 1} />
    <Show when={props.on} fallback={<i>off</i>} />
    <Show when={props.on} fallback={props.n}>
      {props.n}
    </Show>
  </div>
);

export const ServerOnly = () => (
  <div>
    <span $ServerOnly>server</span>
    {count()}
  </div>
);
export const ServerOnlyRoot = () => <aside $ServerOnly>{count()}</aside>;
export const ServerOnlyStatic = () => <aside $ServerOnly>static</aside>;

export const Document = (props: { title: string }) => (
  <html lang="en">
    <head>
      <title>{props.title}</title>
      <meta charset="utf-8" />
    </head>
    <body class={props.title}>
      <div id="app">{count()}</div>
      <script src="/app.js" />
    </body>
  </html>
);
export const StaticDocument = () => (
  <html>
    <head></head>
    <body>
      <main>static</main>
    </body>
  </html>
);
export const Head = (props: { title: string }) => (
  <head>
    <title>{props.title}</title>
  </head>
);
export const Body = () => (
  <body>
    <div>{count()}</div>
  </body>
);
export const BodyStatic = () => <body>static</body>;

export const Events = (props: { on: () => void }) => (
  <div onClick={props.on}>
    <button onInput={() => setCount(1)}>+</button>
    <Child>
      <span onClick={() => setCount(2)}>child</span>
    </Child>
    <span onMouseEnter={props.on}>native</span>
  </div>
);
export const SpreadEvents = (props: Record<string, unknown>) => (
  <div {...props}>
    <span>{count()}</span>
  </div>
);
export const NestedSpread = (props: Record<string, unknown>) => (
  <div>
    <span {...props} />
  </div>
);
export const NoEvents = () => <div onScroll={() => setCount(3)}>x</div>;

export const Properties = (props: { v: string; on: boolean; t: string }) => (
  <form>
    <input value={props.v} checked={props.on} />
    <input value="literal" />
    <input type="text" value={props.v} />
    <textarea value={props.v} />
    <select value={props.v}>
      <option>a</option>
    </select>
    <video muted={props.on} />
    <div textContent={props.t} />
    <div textContent="static" />
    <div innerHTML={props.t} />
    <div innerText={props.t} />
    <div prop:value={props.v} prop:custom={props.v} />
    <div prop:other="x" />
    <span textContent={props.t}>kept</span>
  </form>
);

export const DevWalks = (props: { a: string }) => (
  <div>
    <header>static head</header>
    <nav class={props.a}>dynamic</nav>
    text
    <p>static</p>
    {props.a}
    <section id={props.a}>
      <h1>one</h1>
      <h2 class={props.a}>two</h2>
    </section>
    <a href="/home">home</a>
  </div>
);

export const Fragments = (props: { a: string }) => (
  <>
    <p>{props.a}</p>
    <input value={props.a} />
    text
    {props.a}
  </>
);

export const Nested = (props: { a: string }) => (
  <Child render={() => <div onClick={() => setCount(4)}>{props.a}</div>}>
    {props.a}
    <p>{props.a}</p>
  </Child>
);

declare const Child: any;
