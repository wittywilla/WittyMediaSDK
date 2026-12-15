// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package hostkit

import (
	"os/exec"
	"syscall"
)

func ownGroup(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{CreationFlags: syscall.CREATE_NEW_PROCESS_GROUP, HideWindow: true}
}

// terminate has nothing to send on Windows: the closed standard input is how a process hears.
func terminate(*exec.Cmd) {}

// killGroup ends the program. What it started isn't covered until the sandbox's job object is.
func killGroup(cmd *exec.Cmd) { cmd.Process.Kill() }
