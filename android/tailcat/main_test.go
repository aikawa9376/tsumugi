package main

import "testing"

func TestInvalidAddressIsRejected(t *testing.T) {
	if start("not a tailcat address") != 0 {
		t.Fatal("accepted invalid address")
	}
}

func TestStopUnknownIsSafe(t *testing.T) { stop(0) }
