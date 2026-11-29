import { Ui, Comp } from "./ui";

// Built-ins are aliased and imported in first-use order, after the helpers.
export const a = <Switch><Match when={Ui.x}>m</Match></Switch>;
export const b = <For each={Ui.list}>{Ui.render}</For>;
export const c = <Errored fallback="e"><Loading>l</Loading><Portal mount={Ui.el} /></Errored>;
export const d = <Dynamic component={Ui.c} />;
export const e = <Repeat count={3}>{Ui.row}</Repeat>;
export const f = <Reveal>r</Reveal>;

// Member tags keep their objects; a property that is no identifier is read with a string.
export const g = <Ui.Button.Big x="1" />;
export const h = <For.Item />;
export const j = <_private /> ;
export const k = <$dollar />;

function shadowed() {
  const For = Comp;
  return <For each={1} />;
}

class Host {
  view() {
    return <this.Row />;
  }
  other = () => <this.Cell id="x" />;
}
export { shadowed, Host };
