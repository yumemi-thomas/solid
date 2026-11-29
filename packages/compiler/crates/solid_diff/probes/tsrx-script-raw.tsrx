// A raw `<script>` keeps its payload, `<` and braces included, as a string.
export function Page() @{
  <head>
    <script>if (a < b && c > d) { window.x = { y: "</div>" }; }</script>
    <script type="application/ld+json">{"@context": "https://schema.org", "name": "{x}"}</script>
  </head>
}
