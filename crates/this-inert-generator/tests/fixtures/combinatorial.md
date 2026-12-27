# Labelled combinatorial examples

Run from the workspace root with `cargo test -p this-inert-generator --features harness --test combinatorial_families`.

Every word in `combinatorial.json` gives one whole assignment in the specified order. Each position encodes a Boolean, a one-digit choice label or a one-digit integer. The labels matter. A rotation, reflection or exchange of pieces counts separately if it changes the assignment. With an objective the words list all ties at the stated optimum. The five empty sets require an impossibility certificate.

These are small, fixed examples with independent derivations. The test compares the sorted words, checks the reported certificates and repeats with a different seed and reversed constraints. It does not replay a standalone proof trace.

| Examples | Expected result and construction |
| --- | --- |
| Subsets and parity | Choosing two of five gives 10. Either parity fixes the last of five bits after four free bits, giving 16 each. Requiring both parities gives zero. |
| Permutations, derangements and injections | Three distinct labels have six permutations. Only the two 3-cycles avoid all fixed points. Four distinct picks cannot fit in three labels. |
| Latin squares of order 3 | Six first rows, two cyclic shifts for the second row, then a forced last row. |
| Proper two-colorings | Alternation around the triangle fails. On the square either starting color works. |
| Surjections and words | Remove the two constants from the 16 binary words of length four to get 14 surjections. Forbidding consecutive ones gives eight words by splitting on a final zero or a final 01. |
| Perfect matchings and trees of K4 | Choose the partner of the first vertex in three ways. For trees choose three of the six edges and discard the four isolated triangles, leaving 16. |
| Adjacent pairs in a square | Four sides, plus two diagonals when enabled. |
| Covers and independent sets of C5 | Each of the five nonadjacent pairs maximizes the independent set at two. Their complements minimize the vertex cover at three. |
| Compositions and partitions | Two separators among six positions give 15 weak compositions of four. The partitions of five into at most three parts are 5, 4+1, 3+2, 3+1+1 and 2+2+1. |
| Intervals | Two starts from 0 to 3 must be separated by two or three units. Three unordered pairs give six labelled schedules. An extra unit of clearance leaves two schedules. |
| Tiling a 3 by 2 rectangle | A vertical domino fits on either edge. The two labelled horizontal dominoes exchange rows, giving four tilings. A positive gap rules out every tiling. Minimizing the vertical domino's column leaves two. |
| Four queens | The two column sequences 2413 and 3142 are reflections of one another. |
| Dyck paths | The five balanced length-six paths satisfy the nonnegative prefix condition. The display filter hides all but the first step. |
| Ramsey colorings | With no monochromatic triangle each vertex of K5 has two incident edges of each color. One color is a 5-cycle, giving 5! / 10 = 12 labelled choices. On K6 a vertex has at least three neighbors in one color. Their edges force a monochromatic triangle. |
| Order ideals | In the diamond, omit the least element for the empty ideal, include it and choose any subset of the two middle elements, or include everything. Six ideals result. |
| Knapsack | Capacity seven is attained by exactly the pairs 2+5 and 3+4. |
| Mixed domains | The fact alone and the choice alone give one assignment each. The integer test alone allows either one or two. |
