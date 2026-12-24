package main

import "fmt"

func main() {
	var best, bestLen uint64
	for n := uint64(1); n < 3000000; n++ {
		x, l := n, uint64(1)
		for x != 1 {
			if x%2 == 0 {
				x = x / 2
			} else {
				x = 3*x + 1
			}
			l++
		}
		if l > bestLen {
			bestLen = l
			best = n
		}
	}
	fmt.Println(best)
	fmt.Println(bestLen)
}
