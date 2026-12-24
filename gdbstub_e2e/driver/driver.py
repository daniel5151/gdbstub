"""Runs inside GDB or LLDB, and executes commands sent over by the test.

The test sends one request at a time, named after the method that handles it:

    -----BEGIN CMD-----
    break bump
    -----END-----

...and gets back either an `OK`, or an `ERROR`:

    -----BEGIN ERROR-----
    Function "bump" not defined.
    -----END-----

Anything that a command prints to stdout is picked up by the test as well.
"""

import contextlib
import os
import signal
import socket
import sys
import time

END = "-----END-----"


@contextlib.contextmanager
def terminal():
    """Swap the debugger's stdio for the terminal that the test runs in."""
    tty = os.open("/dev/tty", os.O_RDWR)
    saved = [os.dup(fd) for fd in range(3)]
    stdout, pgrp, tty_pgrp = sys.stdout, os.getpgrp(), os.tcgetpgrp(tty)
    # become the foreground process group, so that Ctrl-C only gets sent to the
    # debugger, as opposed to killing `cargo` and the test along with it
    sigttou = signal.signal(signal.SIGTTOU, signal.SIG_IGN)
    os.setpgid(0, 0)
    os.tcsetpgrp(tty, os.getpgrp())
    for fd in range(3):
        os.dup2(tty, fd)
    # debuggers replace this with something that isn't backed by a file, in
    # which case `input` doesn't support any kind of line editing
    sys.stdout = sys.__stdout__
    print("\n(Ctrl-D resumes the test)", flush=True)
    try:
        yield
    finally:
        sys.stdout.flush()
        sys.stdout = stdout
        for fd, old in enumerate(saved):
            os.dup2(old, fd)
            os.close(old)
        os.tcsetpgrp(tty, tty_pgrp)
        os.setpgid(0, pgrp)
        signal.signal(signal.SIGTTOU, sigttou)
        os.close(tty)


def prompt(text):
    """Yields lines typed by the user, until they press Ctrl-D."""
    while True:
        try:
            yield input(text)
        except KeyboardInterrupt:
            print()
        except EOFError:
            print()
            return


class Gdb:
    # NOTE: this can't use `to_string=True`, since that doesn't include the
    # message explaining why the target stopped.
    def cmd(self, line):
        try:
            gdb.execute(line)
            return True, ""
        except (gdb.error, gdb.MemoryError) as e:
            return False, str(e)
        finally:
            gdb.flush(gdb.STDOUT)
            gdb.flush(gdb.STDERR)

    def eval(self, expr):
        try:
            return True, str(int(gdb.parse_and_eval(expr)))
        except (gdb.error, gdb.MemoryError) as e:
            return False, str(e)


    def interact(self, _):
        gdb.flush(gdb.STDOUT)
        with terminal():
            # these are off, since stdin wasn't a terminal when GDB started
            gdb.execute("set interactive-mode on")
            gdb.execute("set editing on")
            for line in prompt("(gdb) "):
                try:
                    gdb.execute(line, True)
                except (gdb.error, gdb.MemoryError, KeyboardInterrupt) as e:
                    print(str(e) or "Quit")
                gdb.flush(gdb.STDOUT)
            gdb.execute("set editing off")
            gdb.execute("set interactive-mode auto")
        return True, ""


class Lldb:
    def __init__(self, debugger):
        self.debugger = debugger
        self.debugger.SetAsync(False)
        # LLDB prints the target's output from a separate thread, which might
        # only get around to it after a command is done. Don't let it, so that
        # `cmd` can pick up the output instead.
        self.debugger.GetListener().StopListeningForEventClass(
            debugger,
            lldb.SBProcess.GetBroadcasterClassName(),
            lldb.SBProcess.eBroadcastBitSTDOUT,
        )

    def cmd(self, line):
        # this runs as part of a `command script import`, and by default, nested
        # commands use the same context as the outer one. i.e: no process.
        target = self.debugger.GetSelectedTarget()
        thread = target.GetProcess().GetSelectedThread()
        frame = thread.GetSelectedFrame()
        ctx = next((x for x in (frame, thread, target) if x.IsValid()), None)
        ctx = lldb.SBExecutionContext(ctx) if ctx else lldb.SBExecutionContext()

        res = lldb.SBCommandReturnObject()
        interpreter = self.debugger.GetCommandInterpreter()
        interpreter.HandleCommand(line, ctx, res)
        out = (res.GetOutput() or "") + (res.GetError() or "")
        return res.Succeeded(), self._target_output() + out

    def _target_output(self):
        process = self._process()
        return "".join(iter(lambda: process.GetSTDOUT(4096) or "", ""))

    def eval(self, expr):
        frame = self._process().GetSelectedThread().GetSelectedFrame()
        if expr.startswith("$"):
            val = frame.FindRegister(expr[1:])
        else:
            val = frame.EvaluateExpression(expr)
        if not val.IsValid() or val.GetError().Fail():
            return False, val.GetError().GetCString() or "invalid expression"
        return True, str(val.GetValueAsUnsigned())

    # LLDB can't be interrupted while it's blocked in a synchronous `continue`,
    # so resuming and interrupting have to be separate steps.
    def resume(self, _):
        self.debugger.SetAsync(True)
        err = self._process().Continue()
        # `Stop` fails if LLDB hasn't noticed that the process is running yet
        deadline = time.monotonic() + 5
        while err.Success() and self._process().GetState() != lldb.eStateRunning:
            if time.monotonic() > deadline:
                return False, "the process never started running"
            time.sleep(0.001)
        return err.Success(), err.GetCString() or ""

    def interrupt(self, _):
        err = self._process().Stop()
        self.debugger.SetAsync(False)
        if err.Fail():
            return False, err.GetCString()
        return self.cmd("process status")

    def interact(self, _):
        with terminal():
            # LLDB installs its own handler, which does nothing in here
            signal.signal(signal.SIGINT, signal.default_int_handler)
            for line in prompt("(lldb) "):
                # unlike `cmd`, this leaves Python in charge while the process
                # is running, which makes it possible to react to Ctrl-C
                self.debugger.SetAsync(True)
                try:
                    out = self.cmd(line)[1]
                    running = (lldb.eStateRunning, lldb.eStateStepping)
                    while self._process().GetState() in running:
                        try:
                            time.sleep(0.01)
                        except KeyboardInterrupt:
                            self._process().Stop()
                finally:
                    self.debugger.SetAsync(False)
                print((out + self._target_output()).rstrip(), flush=True)
        return True, ""

    def _process(self):
        return self.debugger.GetSelectedTarget().GetProcess()


def serve(debugger):
    sock = socket.socket(socket.AF_UNIX)
    sock.connect(os.environ["GDBSTUB_E2E_CTL"])
    ctl = sock.makefile("rw", encoding="utf-8", errors="replace", newline="\n")
    lines = (line.rstrip("\n") for line in ctl)
    for begin in lines:
        op = begin.replace("-----BEGIN ", "").replace("-----", "").lower()
        arg = "\n".join(iter(lambda: next(lines), END))
        try:
            ok, text = getattr(debugger, op)(arg)
            if END in text.split("\n"):
                raise ValueError("output contains %r" % END)
        except Exception as e:  # a test should fail on this, not hang
            ok, text = False, "driver error: %r" % e
        status = "OK" if ok else "ERROR"
        ctl.write("-----BEGIN %s-----\n%s\n%s\n" % (status, text, END))
        ctl.flush()


def __lldb_init_module(debugger, _):
    serve(Lldb(debugger))


try:
    import gdb

    serve(Gdb())
except ImportError:
    import lldb
