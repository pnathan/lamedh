# Consing benchmark summary

Median ns per operation (lower is better).

| workload | lamedh-0.5.0 | lamedh-0.4.1 | sbcl | chez | rust | rust-vec | lamedh-0.5.0 vs lamedh-0.4.1 | lamedh-0.5.0 / sbcl | lamedh-0.5.0 / rust |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| cons-build | 688 | 1,065 | 9.6 | 3.0 | 52.2 | 0.19 | 1.55x faster | 72x | 13x |
| length | 7.1 | 7.9 | 2.5 | 3.3 | 5.3 | 0.00 | 1.12x faster | 3x | 1x |
| reverse | 911 | 1,410 | 4.6 | 9.8 | 50.9 | 0.63 | 1.55x faster | 197x | 18x |
| reverse-lisp | 969 | 1,770 | 5.1 | 6.0 | 53.8 |  | 1.83x faster | 190x | 18x |
| append | 154 | 147 | 11.9 | 20.3 | 142 | 0.58 | 0.96x faster | 13x | 1x |
| mapcar | 332 | 416 | 6.1 | 9.1 | 123 | 0.59 | 1.26x faster | 54x | 3x |
| filter | 1,779 | 3,090 | 19.2 | 10.4 | 52.4 | 0.62 | 1.74x faster | 92x | 34x |
| fold | 1,039 | 2,119 | 6.0 | 4.6 | 3.4 | 0.14 | 2.04x faster | 172x | 307x |
| nth | 1,613 | 1,939 | 730 | 846 | 770 |  | 1.20x faster | 2x | 2x |
| sort | 2,154 | 2,429 | 200 | 142 | 76.1 | 19.0 | 1.13x faster | 11x | 28x |
| msort | 64,305 | 86,741 | 347 | 274 | 3,815 |  | 1.35x faster | 185x | 17x |
| equal | 1,323 | 1,766 | 3.2 | 31.4 | 5.5 |  | 1.33x faster | 410x | 241x |
| binary-trees | 1,381 | 2,030 | 12.8 | 5.9 | 44.5 | 16.8 | 1.47x faster | 107x | 31x |
| bst-insert | 50,124 | 66,814 | 385 | 358 | 2,162 | 23.1 | 1.33x faster | 130x | 23x |
| bst-lookup | 24,589 | 38,301 | 172 | 160 | 349 | 64.3 | 1.56x faster | 143x | 70x |
| bst-fold | 2,492 | 3,506 | 16.6 | 15.9 | 44.8 | 1.4 | 1.41x faster | 150x | 56x |
| rb-insert | 166,134 | 214,413 | 833 | 773 | 4,270 |  | 1.29x faster | 199x | 39x |
| rb-lookup | 31,546 | 44,764 | 217 | 235 | 623 |  | 1.42x faster | 145x | 51x |
| deriv | 103,931 | 147,469 | 659 | 510 | 2,095 |  | 1.42x faster | 158x | 50x |
| simplify | 502,456 | 726,338 | 2,532 | 2,031 | 8,411 |  | 1.45x faster | 198x | 60x |
| alist-16 | 1,160 | 1,839 | 16.3 | 13.5 | 26.5 |  | 1.59x faster | 71x | 44x |
| alist-256 | 1,516 | 1,863 | 220 | 233 | 261 |  | 1.23x faster | 7x | 6x |
| hash-put-sym | 1,278 | 1,712 | 74.3 | 42.1 | 30.5 |  | 1.34x faster | 17x | 42x |
| hash-get-sym | 1,114 | 1,544 | 28.1 | 14.6 | 11.8 |  | 1.39x faster | 40x | 95x |
| hash-put-int | 1,135 | 1,596 | 53.8 | 29.5 | 37.0 |  | 1.41x faster | 21x | 31x |
| hash-get-int | 1,036 | 1,417 | 18.9 | 23.5 | 12.7 |  | 1.37x faster | 55x | 82x |
| intern | 1,245 | 1,626 | 132 | 127 | 34.7 |  | 1.31x faster | 9x | 36x |
| numstr | 5,841 | 8,490 | 139 | 275 | 52.4 |  | 1.45x faster | 42x | 111x |
| drop-1m | 32.5 | 190 | 10.7 | 13.2 | 33.3 | 0.00 | 5.85x faster | 3x | 1x |
| lht-put-sym | 37,448 | 45,048 | 73.5 |  |  |  | 1.20x faster | 509x |  |
| lht-get-sym | 9,351 | 12,319 | 23.5 |  |  |  | 1.32x faster | 398x |  |

## Peak RSS of a live 10^6-element list

| impl | RSS, empty (KiB) | RSS, 10^6 cells (KiB) | bytes per cell | measured by |
|---|---:|---:|---:|---|
| lamedh-0.5.0 | 25,692 | 117,768 | 94 | rss |
| lamedh-0.4.1 | 24,744 | 116,896 | 94 | rss |
| sbcl | 22,924 | 38,552 | 16 | allocated |
| chez | 49,600 | 49,492 | 16 | allocated |
| rust | 2,624 | 65,020 | 64 | rss |
