# Labelled combinatorial examples

Run from the workspace root with `cargo test -p this-inert-generator --features harness --test combinatorial_families`.

Every word in `combinatorial.json` gives one whole assignment in the order of the listed facts, followed by choice labels and then integers. Each occupies one digit. A fact and a choice with the same digit belong to different domains. The labels matter. A rotation, reflection or exchange of pieces counts separately if it changes the assignment. With an objective the words list all ties at the stated optimum. The eight empty sets require an impossibility certificate.

The four objectives admit worse feasible assignments. Their exclusions must therefore carry a cost bound. The two minimizations start at ideal zero. For maximization, the independent set on the five-cycle has cost 5 − 2 = 3 and the knapsack has cost 14 − 7 = 7. The test checks these costs independently of the reported objective value.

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
| Proper three-colorings | K3 has six permutations of the colors. K4 requires four colors. |
| Partitions into two blocks | Fix the block of the first element. The other three elements have seven nonempty subsets for the other block. |
| Linear extensions | In the diamond the least and greatest elements are fixed, leaving two orders for the middle elements. |
| Transversals of the cyclic Latin square | Choose one column in each row with distinct columns and symbols. The three cyclic shifts work. In each other permutation the row plus column modulo three is constant. |
| Three distinct positive parts of six | The minimum sum is already 3+2+1, so only 321 works in descending order. |
| Schur with two colors | Monochromatic sums are forbidden, including a summand twice. Doubling 1 and 2 puts 1 and 4 together. The sum 1+3 forces 3 opposite 1. This gives two complementary colorings on 1 to 4. At 5 the sums 1+4 and 2+3 exclude both colors. |
| Fano plane | Seven points split into two colors have at least nine same-color pairs. Each pair is on exactly one line. If every line used both colors, there would be only seven such pairs. Removing line 123 forces its points to share a color. At most one of the four remaining points can have that color. All five choices work for either color, giving ten labelled assignments. |

## All simple labelled graphs on four vertices

The companion test enumerates the 64 edge sets on four vertices. For each of three questions it checks every returned assignment against the graph, checks uniqueness within each answer and requires a certificate of exhaustion or impossibility. These checks make the returned pairs (graph, assignment) a subset of the expected pairs. The following independent totals then rule out any omission, including on an individual graph.

- A spanning tree is a star (4 choices of centre) or a path (4! / 2 choices). Each tree belongs to 8 graphs, giving 128 pairs.
- Matchings have size zero, one or two. The empty matching belongs to all 64 graphs, each of 6 edges to 32 graphs and each of 3 perfect matchings to 16 graphs. The total is 304.
- A proper two-coloring allows only edges crossing between the two color classes. The 2 constant colorings, 8 splits of type 1+3 and 6 balanced splits give 2 + 8 × 8 + 6 × 16 = 162 pairs. Colors are labelled.
