package main

/*
#include <stdint.h>
*/
import "C"

import (
	"context"
	"io"
	"net"
	"sync"

	"github.com/tailscale/tailcat"
)

type bridge struct {
	listener    net.Listener
	client      *tailcat.Client
	cancel      context.CancelFunc
	mu          sync.Mutex
	connections map[net.Conn]bool
}

var bridges = struct {
	sync.Mutex
	entries map[int]*bridge
}{entries: make(map[int]*bridge)}

func start(address string) int {
	if _, err := tailcat.ParseAddr(tailcat.Addr(address)); err != nil {
		return 0
	}
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return 0
	}
	ctx, cancel := context.WithCancel(context.Background())
	client := tailcat.NewClient(tailcat.Addr(address))
	client.Logf = func(string, ...any) {}
	b := &bridge{listener: listener, client: client, cancel: cancel, connections: make(map[net.Conn]bool)}
	port := listener.Addr().(*net.TCPAddr).Port
	bridges.Lock()
	bridges.entries[port] = b
	bridges.Unlock()
	go func() {
		for {
			conn, err := listener.Accept()
			if err != nil {
				return
			}
			b.mu.Lock()
			if ctx.Err() != nil {
				b.mu.Unlock()
				conn.Close()
				return
			}
			b.connections[conn] = true
			b.mu.Unlock()
			go func() {
				defer func() { conn.Close(); b.mu.Lock(); delete(b.connections, conn); b.mu.Unlock() }()
				remote, err := client.DialTCPPort(ctx, 47130)
				if err != nil {
					return
				}
				defer remote.Close()
				go func() {
					io.Copy(remote, conn)
					if c, ok := remote.(interface{ CloseWrite() error }); ok {
						c.CloseWrite()
					}
				}()
				io.Copy(conn, remote)
			}()
		}
	}()
	return port
}

func stop(port int) {
	bridges.Lock()
	b := bridges.entries[port]
	delete(bridges.entries, port)
	bridges.Unlock()
	if b == nil {
		return
	}
	b.cancel()
	b.listener.Close()
	b.mu.Lock()
	for c := range b.connections {
		c.Close()
	}
	b.mu.Unlock()
	b.client.Close()
}

//export TailcatStart
func TailcatStart(address *C.char) C.int { return C.int(start(C.GoString(address))) }

//export TailcatStop
func TailcatStop(port C.int) { stop(int(port)) }

func main() {}
