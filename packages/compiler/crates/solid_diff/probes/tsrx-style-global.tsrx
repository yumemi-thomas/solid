// `:global(...)`, `@keyframes`, `@media`, combinators and pseudo-elements.
export function View() @{
  <>
    <style>
      :global(body) { margin: 0 }
      .a :global(.b) { color: red }
      @keyframes spin { from { transform: rotate(0) } to { transform: rotate(360deg) } }
      @media (min-width: 10px) { .a { color: blue } }
      .a > .c + .d ~ .e { color: green }
      .a:hover::before { content: "x" }
    </style>
    <div class="a"><p class="c" /><p class="d" /><p class="e" /></div>
  </>
}
