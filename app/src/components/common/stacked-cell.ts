/**
 * The class of a cell in a table that stacks below the medium width (milestone M5-0A, item 15, and M5-D for the Connected
 * applications list): below `md` the cell is a block of its own, with its column's name above it (`data-label`), and from `md` on it
 * is a table cell. The table and its rows take the same stacking classes; see the administration's connections card.
 */
export const STACKED_CELL_CLASS =
  'block p-0 before:mb-1 before:block before:text-xs before:font-medium before:text-muted-foreground before:content-[attr(data-label)] md:table-cell md:p-2 md:before:content-none';
