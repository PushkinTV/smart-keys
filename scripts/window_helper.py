"""Помощник window_test.cjs: запускает SmartKeys, показывает и трогает его окна.

    python window_helper.py hidden|visible <программа> [ключи…]

hidden — на отдельном невидимом рабочем столе: окна, иконки и нажатия на экран не
попадают, поэтому проверка не мешает человеку. visible — на обычном: только там
работают настоящие клавиши, это для пустой машины.
Первая строка ответа — номер процесса. Дальше на каждую строку ввода одна строка:
  window             номер процесса, видно ли окно настроек, размер и место, не ушло ли
                     под панель задач или за край экрана
  close              закрыть окно настроек крестиком
  left               щёлкнуть иконку в трее левой кнопкой
  dialog <путь>      выбрать этот файл в открытом окне выбора программы
  click <x> <y>      щёлкнуть настоящей мышью в этой точке окна настроек
  type ru|en <текст> набрать текст в окне настроек настоящими клавишами
  screen <файл.png>  снимок всего экрана
  end                завершить основную программу
"""
import ctypes as c
import ctypes.wintypes as w
import os
import subprocess
import sys
import threading
import time

sys.stdout.reconfigure(encoding="utf-8")
sys.stdin.reconfigure(encoding="utf-8")
user, kernel = c.WinDLL("user32", use_last_error=True), c.WinDLL("kernel32", use_last_error=True)


class STARTUPINFO(c.Structure):
    _fields_ = ([("cb", w.DWORD), ("r", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR)]
                + [(n, w.DWORD) for n in "x y xs ys xc yc fill flags".split()]
                + [("show", w.WORD), ("cb2", w.WORD), ("r2", c.c_void_p), ("i", w.HANDLE), ("o", w.HANDLE), ("e", w.HANDLE)])


class PROCESS(c.Structure):
    _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]


class GUITHREADINFO(c.Structure):
    _fields_ = [("cb", w.DWORD), ("flags", w.DWORD)] + [(n, w.HWND) for n in "active focus capture menu size caret".split()] + [("rect", w.RECT)]


class JOBLIMITS(c.Structure):
    _fields_ = [("times", c.c_int64 * 2), ("flags", w.DWORD), ("rest", c.c_size_t * 15)]


class MONITORINFO(c.Structure):
    _fields_ = [("cb", w.DWORD), ("whole", w.RECT), ("free", w.RECT), ("flags", w.DWORD)]


for lib, name, res, args in [
    (user, "MonitorFromWindow", w.HANDLE, [w.HWND, w.DWORD]),
    (user, "GetMonitorInfoW", w.BOOL, [w.HANDLE, c.POINTER(MONITORINFO)]),
    (user, "CreateDesktopW", w.HANDLE, [w.LPCWSTR, c.c_void_p, c.c_void_p, w.DWORD, w.DWORD, c.c_void_p]),
    (user, "SetThreadDesktop", w.BOOL, [w.HANDLE]),
    (user, "PostMessageW", w.BOOL, [w.HWND, w.UINT, w.WPARAM, w.LPARAM]),
    (user, "SendMessageW", c.c_ssize_t, [w.HWND, w.UINT, w.WPARAM, c.c_void_p]),
    (user, "FindWindowW", w.HWND, [w.LPCWSTR, w.LPCWSTR]),
    (user, "FindWindowExW", w.HWND, [w.HWND, w.HWND, w.LPCWSTR, w.LPCWSTR]),
    (user, "GetDlgItem", w.HWND, [w.HWND, c.c_int]),
    (user, "GetForegroundWindow", w.HWND, []),
    (user, "GetGUIThreadInfo", w.BOOL, [w.DWORD, c.POINTER(GUITHREADINFO)]),
    (user, "GetWindowThreadProcessId", w.DWORD, [w.HWND, c.POINTER(w.DWORD)]),
    (user, "GetWindowTextW", c.c_int, [w.HWND, w.LPWSTR, c.c_int]),
    (user, "GetWindowRect", w.BOOL, [w.HWND, c.POINTER(w.RECT)]),
    (user, "IsWindowVisible", w.BOOL, [w.HWND]),
    (user, "LoadKeyboardLayoutW", w.HANDLE, [w.LPCWSTR, w.UINT]),
    (kernel, "CreateProcessW", w.BOOL, [w.LPCWSTR, w.LPWSTR, c.c_void_p, c.c_void_p, w.BOOL, w.DWORD, c.c_void_p, w.LPCWSTR, c.c_void_p, c.c_void_p]),
    (kernel, "CreateJobObjectW", w.HANDLE, [c.c_void_p, w.LPCWSTR]),
    (kernel, "SetInformationJobObject", w.BOOL, [w.HANDLE, c.c_int, c.c_void_p, w.DWORD]),
    (kernel, "AssignProcessToJobObject", w.BOOL, [w.HANDLE, w.HANDLE]),
    (kernel, "ResumeThread", w.DWORD, [w.HANDLE]),
    (kernel, "TerminateProcess", w.BOOL, [w.HANDLE, w.UINT]),
    (kernel, "OpenProcess", w.HANDLE, [w.DWORD, w.BOOL, w.DWORD]),
    (kernel, "CloseHandle", w.BOOL, [w.HANDLE]),
    (kernel, "QueryFullProcessImageNameW", w.BOOL, [w.HANDLE, w.DWORD, w.LPWSTR, c.POINTER(w.DWORD)]),
]:
    f = getattr(lib, name)
    f.restype, f.argtypes = res, args
EachWindow = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
WM_CLOSE, WM_SETTEXT, WM_COMMAND, WM_INPUTLANGCHANGEREQUEST = 0x10, 0x0C, 0x111, 0x50
WM_TRAY, WM_LBUTTONUP = 0x8001, 0x0202


def owner(hwnd):
    pid = w.DWORD()
    user.GetWindowThreadProcessId(hwnd, c.byref(pid))
    return pid.value


def program(pid):
    handle = kernel.OpenProcess(0x1000, False, pid)
    name, size = c.create_unicode_buffer(1024), w.DWORD(1024)
    kernel.QueryFullProcessImageNameW(handle, 0, name, c.byref(size))
    kernel.CloseHandle(handle)
    return name.value.rsplit("\\", 1)[-1].lower()


def panels(what):
    """Окна программы smart_keys_settings, у которых подходят заголовок и класс."""
    found = []

    def look(hwnd, _):
        title, cls = c.create_unicode_buffer(100), c.create_unicode_buffer(100)
        user.GetWindowTextW(hwnd, title, 100)
        user.GetClassNameW(hwnd, cls, 100)
        if what(title.value, cls.value) and program(owner(hwnd)) == "smart_keys_settings.exe":
            found.append(hwnd)
        return True
    user.EnumWindows(EachWindow(look), 0)
    return found


def panel():
    return next(iter(panels(lambda title, cls: title == "SmartKeys")), None)


def window():
    hwnd = panel()
    if not hwnd:
        return "нет"
    r, screen = w.RECT(), MONITORINFO(cb=c.sizeof(MONITORINFO))
    user.GetWindowRect(hwnd, c.byref(r))
    user.GetMonitorInfoW(user.MonitorFromWindow(hwnd, 2), c.byref(screen))
    free = screen.free
    fits = r.left >= free.left and r.top >= free.top and r.right <= free.right and r.bottom <= free.bottom
    seen = "видно" if user.IsWindowVisible(hwnd) else "скрыто"
    return f"{owner(hwnd)} {seen} {r.right - r.left}x{r.bottom - r.top}+{r.left}+{r.top} {'целиком' if fits else 'не влезло'}"


def close():
    hwnd = panel()
    return bool(hwnd and user.PostMessageW(hwnd, WM_CLOSE, 0, 0))


def left():
    hwnd = user.FindWindowW("SmartKeysHiddenWindowClass", None)
    return bool(hwnd and user.PostMessageW(hwnd, WM_TRAY, 0, WM_LBUTTONUP))


def dialog(path):
    asked, tries = 0, 0
    for _ in range(150):
        time.sleep(0.1)
        found = panels(lambda _, cls: cls == "#32770")
        if asked and not found:
            return True
        main = [hwnd for hwnd in found if user.GetDlgItem(hwnd, 1148)]
        if main and len(found) > 1:
            # Пока окно открывает свою папку, путь оно понимает неверно и жалуется.
            user.PostMessageW(next(hwnd for hwnd in found if hwnd not in main), WM_CLOSE, 0, 0)
            asked = 0
        elif main and time.monotonic() > asked + 3:
            tries += 1
            if tries > 3:
                break
            # Поле имени файла: список, внутри него список попроще, внутри строка ввода.
            box = user.GetDlgItem(main[0], 1148)
            for cls in ("ComboBox", "Edit"):
                box = user.FindWindowExW(box, None, cls, None) or box
            time.sleep(0.3)
            user.SendMessageW(box, WM_SETTEXT, 0, c.create_unicode_buffer(path))
            user.PostMessageW(main[0], WM_COMMAND, 1, 0)
            asked = time.monotonic()
    return False


def click(x, y):
    import live_e2e_test as live
    top = panel()
    live.MINE.add(top)
    at = w.POINT(int(x), int(y))
    user.ClientToScreen(top, c.byref(at))
    live.click(at.x, at.y)
    return user.GetForegroundWindow() == top


def type_text(lang, text):
    import live_e2e_test as live
    top = panel()
    if user.GetForegroundWindow() != top:
        return False
    live.MINE.add(top)
    info = GUITHREADINFO(cb=c.sizeof(GUITHREADINFO))
    user.GetGUIThreadInfo(0, c.byref(info))
    user.PostMessageW(info.focus or top, WM_INPUTLANGCHANGEREQUEST, 0, live.HKL[lang])
    time.sleep(0.4)
    live.keys(text, lang, 0.03)
    return True


def tie(process):
    """Программа не переживёт этот скрипт, даже если его самого закроют силой."""
    job = kernel.CreateJobObjectW(None, None)
    limits = JOBLIMITS(flags=0x2000)
    if not (kernel.SetInformationJobObject(job, 9, c.byref(limits), c.sizeof(limits))
            and kernel.AssignProcessToJobObject(job, process)):
        kernel.TerminateProcess(process, 1)
        sys.exit("программа не привязалась к проверке")


def screen(path):
    return subprocess.run(["powershell", "-NoProfile", "-Command", f'''
        Add-Type -AssemblyName System.Drawing, System.Windows.Forms
        $all = [Windows.Forms.SystemInformation]::VirtualScreen
        $image = New-Object Drawing.Bitmap $all.Width, $all.Height
        [Drawing.Graphics]::FromImage($image).CopyFromScreen($all.Location, [Drawing.Point]::Empty, $all.Size)
        $image.Save('{path}')''']).returncode == 0


def main():
    hidden, command = sys.argv[1] == "hidden", sys.argv[2:]
    si, pi = STARTUPINFO(), PROCESS()
    si.cb = c.sizeof(STARTUPINFO)
    if hidden:
        desktop = user.CreateDesktopW("SmartKeysTest", None, None, 0, 0x10000000, None)
        if not desktop or not user.SetThreadDesktop(desktop):
            sys.exit(f"рабочий стол не создан: {c.get_last_error()}")
        si.desktop = "WinSta0\\SmartKeysTest"
    line = c.create_unicode_buffer(subprocess.list2cmdline(command))
    if not kernel.CreateProcessW(None, line, None, None, False, 4, None, None, c.byref(si), c.byref(pi)):
        sys.exit(f"не запустилось: {c.get_last_error()}")
    tie(pi.process)
    kernel.ResumeThread(pi.thread)
    print(pi.pid, flush=True)

    def end():
        return bool(kernel.TerminateProcess(pi.process, 1))
    watchdog = threading.Timer(120, os._exit, [1])
    watchdog.daemon = True
    watchdog.start()
    # Команда и сколько у неё слов: последнее может быть с пробелами.
    commands = {"window": (window, 0), "close": (close, 0), "left": (left, 0), "dialog": (dialog, 1),
                "click": (click, 2), "type": (type_text, 2), "screen": (screen, 1), "end": (end, 0)}
    for text in sys.stdin:
        name, *rest = text.rstrip("\n").split(" ", 1)
        run, count = commands[name]
        print(run(*(rest[0].split(" ", count - 1) if rest else [])), flush=True)


if __name__ == "__main__":
    main()
