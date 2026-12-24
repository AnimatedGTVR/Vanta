package main

import "fmt"

func main() {
	const size = 4000
	var inside int64
	for py := 0; py < size; py++ {
		ci := float64(py)*2.5/float64(size) - 1.25
		for px := 0; px < size; px++ {
			cr := float64(px)*2.5/float64(size) - 2.0
			zr, zi := 0.0, 0.0
			k := 0
			for k < 100 && zr*zr+zi*zi <= 4.0 {
				t := zr*zr - zi*zi + cr
				zi = 2.0*zr*zi + ci
				zr = t
				k++
			}
			if k == 100 {
				inside++
			}
		}
	}
	fmt.Println(inside)
}
