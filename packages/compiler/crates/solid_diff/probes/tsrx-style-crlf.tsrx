// CRLF line ends inside the stylesheet: the hash drops the carriage returns.
export function View() @{
  <>
    <style>
      .x {
        color: red;
      }
    </style>
    <div class="x" />
  </>
}
