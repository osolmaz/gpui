gpui: `hover` and `group_hover` styles now update when scrolling or a layout
change puts something else under a resting pointer. Before, elements could stay
highlighted under a newly opened overlay until the mouse moved.
