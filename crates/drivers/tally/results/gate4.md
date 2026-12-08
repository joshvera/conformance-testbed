## gate4-0.01.json: eps 0.01, 50 programs x 400 runs
- chi-square 189.3 on 178 df, p = 0.2677: pass at 1%
- runs where a bug fired and the run passed: 0
- failures with nothing fired: 0
- worst three programs (chi-square per df; observed; expected; signatures the simulator gives 0):
  - 4.78: {'move': 12, 'pass': 108, 'sum': 280} vs {'sum': 297.0, 'move': 5.4, 'mixed': 2.4, 'barrier': 1.0, 'pass': 94.1} 
  - 2.98: {'barrier': 3, 'incr': 5, 'mixed': 10, 'move': 7, 'pass': 172, 'sum': 203} vs {'mixed': 13.6, 'incr': 2.0, 'sum': 194.2, 'move': 10.4, 'barrier': 0.9, 'pass': 179.1} 
  - 2.23: {'barrier': 1, 'incr': 3, 'mixed': 6, 'move': 5, 'pass': 180, 'sum': 205} vs {'incr': 9.9, 'move': 5.8, 'mixed': 13.3, 'sum': 186.5, 'barrier': 1.8, 'pass': 182.7} 
## gate4-0.2.json: eps 0.2, 50 programs x 400 runs
- chi-square 211.1 on 214 df, p = 0.5427: pass at 1%
- runs where a bug fired and the run passed: 0
- failures with nothing fired: 0
- worst three programs (chi-square per df; observed; expected; signatures the simulator gives 0):
  - 3.07: {'mixed': 44, 'move': 76, 'pass': 44, 'sum': 236} vs {'move': 92.8, 'sum': 224.0, 'mixed': 32.0, 'pass': 51.2} 
  - 2.64: {'barrier': 6, 'incr': 79, 'mixed': 139, 'move': 83, 'pass': 23, 'sum': 70} vs {'mixed': 141.1, 'incr': 82.1, 'move': 100.2, 'sum': 52.4, 'pass': 21.5, 'barrier': 2.7} 
  - 2.42: {'barrier': 7, 'incr': 154, 'mixed': 80, 'move': 21, 'pass': 23, 'sum': 115} vs {'mixed': 88.2, 'sum': 92.7, 'incr': 177.2, 'move': 15.1, 'barrier': 5.4, 'pass': 21.5} 
