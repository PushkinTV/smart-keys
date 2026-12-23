// Окно для живых проверок: обычное многострочное поле и поле пароля.
//
// Команды приходят строками на стандартный ввод, на каждую — одна строка JSON в ответ.
// Нажатия сюда не посылают: их, как настоящие, отправляет другая программа. Заодно умеет
// рассказать, какая программа впереди и что показывает чужое окно (`tree`).

#import <Carbon/Carbon.h>
#import <Cocoa/Cocoa.h>
#include <time.h>

static NSWindow *window;
static NSTextView *field;
static NSSecureTextField *secret;
static NSMutableArray *events;

static double nowMs(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }

static TISInputSourceRef findSource(NSString *name) {
    NSDictionary *want = @{(__bridge NSString *)kTISPropertyInputSourceID : name};
    NSArray *found = CFBridgingRelease(TISCreateInputSourceList((__bridge CFDictionaryRef)want, true));
    return found.count ? (TISInputSourceRef)CFBridgingRetain(found.firstObject) : NULL;
}

static NSString *currentLayout(void) {
    TISInputSourceRef now = TISCopyCurrentKeyboardLayoutInputSource();
    NSString *name = [(__bridge NSString *)TISGetInputSourceProperty(now, kTISPropertyInputSourceID) copy];
    CFRelease(now);
    return name ?: @"";
}

// Что видно в чужой программе: этим же путём её читают программы для незрячих.
static id attribute(AXUIElementRef element, NSString *name) {
    CFTypeRef value = NULL;
    AXUIElementCopyAttributeValue(element, (__bridge CFStringRef)name, &value);
    return CFBridgingRelease(value);
}

static NSDictionary *describe(AXUIElementRef element, int depth) {
    NSMutableDictionary *out = [NSMutableDictionary new];
    for (NSString *name in @[ @"Role", @"Title", @"Value", @"Description", @"Help", @"Enabled", @"MenuItemMarkChar" ]) {
        id value = attribute(element, [@"AX" stringByAppendingString:name]);
        if ([value isKindOfClass:NSString.class] || [value isKindOfClass:NSNumber.class]) out[name] = value;
    }
    CGPoint at = CGPointZero;
    CGSize size = CGSizeZero;
    id position = attribute(element, @"AXPosition"), extent = attribute(element, @"AXSize");
    if (position && extent) {
        AXValueGetValue((__bridge AXValueRef)position, kAXValueCGPointType, &at);
        AXValueGetValue((__bridge AXValueRef)extent, kAXValueCGSizeType, &size);
        out[@"at"] = @[ @(at.x), @(at.y), @(size.width), @(size.height) ];
    }
    NSMutableArray *children = [NSMutableArray new];
    for (id child in depth ? attribute(element, @"AXChildren") : nil) {
        [children addObject:describe((__bridge AXUIElementRef)child, depth - 1)];
    }
    if (children.count) out[@"children"] = children;
    return out;
}

static NSDictionary *tree(pid_t pid) {
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    AXUIElementSetMessagingTimeout(app, 3);
    NSMutableDictionary *out = [describe(app, 40) mutableCopy];
    id extras = attribute(app, @"AXExtrasMenuBar");
    if (extras) out[@"extras"] = describe((__bridge AXUIElementRef)extras, 6);
    CFRelease(app);
    return out;
}

// Нажимает кнопку с такой надписью, даже если она за краем окна.
static BOOL push(AXUIElementRef element, NSString *label, int depth) {
    if ([attribute(element, @"AXRole") isEqual:@"AXButton"]) {
        for (NSString *name in @[ @"AXTitle", @"AXDescription" ]) {
            if ([attribute(element, name) isEqual:label]) {
                return AXUIElementPerformAction(element, kAXPressAction) == kAXErrorSuccess;
            }
        }
    }
    for (id child in depth ? attribute(element, @"AXChildren") : nil) {
        if (push((__bridge AXUIElementRef)child, label, depth - 1)) return YES;
    }
    return NO;
}

static NSView *box(NSString *name) { return [name isEqual:@"secret"] ? secret : field; }

static NSDictionary *run(NSString *command, NSString *arg) {
    if ([command isEqual:@"front"]) {
        [NSApp activateIgnoringOtherApps:YES];
        [window makeKeyAndOrderFront:nil];
    } else if ([command isEqual:@"clear"]) {
        field.string = secret.stringValue = @"";
        [field.undoManager removeAllActions];
        [events removeAllObjects];
    } else if ([command isEqual:@"focus"]) {
        [window makeFirstResponder:box(arg)];
    } else if ([@[ @"select", @"enable", @"disable" ] containsObject:command]) {
        TISInputSourceRef source = findSource(arg);
        if (!source) return @{@"error" : @"нет такой раскладки"};
        BOOL off = [command isEqual:@"disable"];
        OSStatus status = off ? TISDisableInputSource(source) : TISEnableInputSource(source);
        if ([command isEqual:@"select"]) status = TISSelectInputSource(source);
        CFRelease(source);
        if (status) return @{@"error" : @(status)};
    } else if ([command isEqual:@"point"]) {
        // Точка внутри поля в координатах экрана: у событий мыши ноль слева вверху.
        NSArray<NSString *> *xy = [arg componentsSeparatedByString:@" "];
        NSRect at = NSMakeRect(xy[1].doubleValue, xy[2].doubleValue, 0, 0);
        NSView *view = box(xy[0]);
        if (!view.isFlipped) at.origin.y = view.bounds.size.height - at.origin.y;
        NSPoint p = [window convertRectToScreen:[view convertRect:at toView:nil]].origin;
        return @{@"x" : @(p.x), @"y" : @(NSMaxY(NSScreen.screens[0].frame) - p.y)};
    } else if ([command isEqual:@"events"]) {
        return @{@"events" : events};
    } else if ([command isEqual:@"tree"]) {
        return tree(arg.intValue);
    } else if ([command isEqual:@"push"]) {
        NSRange space = [arg rangeOfString:@" "];
        AXUIElementRef app = AXUIElementCreateApplication(arg.intValue);
        BOOL done = push(app, [arg substringFromIndex:NSMaxRange(space)], 40);
        CFRelease(app);
        return @{@"done" : @(done)};
    } else if ([command isEqual:@"frontmost"]) {
        NSRunningApplication *app = NSWorkspace.sharedWorkspace.frontmostApplication;
        return @{@"pid" : @(app.processIdentifier), @"id" : app.bundleIdentifier ?: @""};
    } else if ([command isEqual:@"secure"]) {
        // Где-то открыто поле пароля.
        return @{@"on" : @(IsSecureEventInputEnabled() != 0)};
    } else if ([command isEqual:@"smart"]) {
        // Автозамена самой macOS: по умолчанию она включена у всех.
        BOOL on = [arg isEqual:@"on"];
        field.automaticSpellingCorrectionEnabled = field.automaticTextReplacementEnabled = on;
        field.automaticQuoteSubstitutionEnabled = field.automaticDashSubstitutionEnabled = on;
        field.continuousSpellCheckingEnabled = on;
    } else if (![command isEqual:@"read"]) {
        return @{@"error" : @"неизвестная команда"};
    }
    return @{
        @"text" : field.string,
        @"secret" : secret.stringValue,
        @"layout" : currentLayout(),
        @"front" : @(NSApp.active && window.keyWindow),
        @"pid" : @(getpid()),
    };
}

static void obey(void) {
    char line[1024];
    while (fgets(line, sizeof line, stdin)) {
        NSString *text = [@(line) stringByTrimmingCharactersInSet:NSCharacterSet.newlineCharacterSet];
        NSRange space = [text rangeOfString:@" "];
        BOOL alone = space.location == NSNotFound;
        NSString *command = alone ? text : [text substringToIndex:space.location];
        NSString *arg = alone ? @"" : [text substringFromIndex:NSMaxRange(space)];
        dispatch_sync(dispatch_get_main_queue(), ^{
            NSData *json = [NSJSONSerialization dataWithJSONObject:run(command, arg) options:0 error:nil];
            fwrite(json.bytes, 1, json.length, stdout);
            fputc('\n', stdout);
            fflush(stdout);
        });
    }
    exit(0);
}

static NSTextView *plainField(NSRect frame) {
    NSTextView *view = [[NSTextView alloc] initWithFrame:frame];
    view.richText = NO;
    view.font = [NSFont systemFontOfSize:16];
    // Своя автозамена macOS здесь только спутала бы проверку.
    view.automaticSpellingCorrectionEnabled = NO;
    view.automaticTextReplacementEnabled = NO;
    view.automaticQuoteSubstitutionEnabled = NO;
    view.automaticDashSubstitutionEnabled = NO;
    view.automaticTextCompletionEnabled = NO;
    view.continuousSpellCheckingEnabled = NO;
    view.allowsUndo = YES;
    return view;
}

// Без меню «Правка» в macOS не работают ни ⌘A, ни ⌘V.
static NSMenu *editMenu(void) {
    NSMenu *bar = [NSMenu new], *edit = [[NSMenu alloc] initWithTitle:@"Правка"];
    [bar addItem:[NSMenuItem new]];
    [bar.itemArray[0] setSubmenu:edit];
    [edit addItemWithTitle:@"Скопировать" action:@selector(copy:) keyEquivalent:@"c"];
    [edit addItemWithTitle:@"Вставить" action:@selector(paste:) keyEquivalent:@"v"];
    [edit addItemWithTitle:@"Выбрать все" action:@selector(selectAll:) keyEquivalent:@"a"];
    return bar;
}

int main(void) {
    @autoreleasepool {
        events = [NSMutableArray new];
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSApp.mainMenu = editMenu();
        window = [[NSWindow alloc] initWithContentRect:NSMakeRect(180, 260, 680, 240)
                                             styleMask:NSWindowStyleMaskTitled
                                               backing:NSBackingStoreBuffered
                                                 defer:NO];
        window.title = @"Проверка SmartKeys — не печатайте";
        field = plainField(NSMakeRect(10, 50, 660, 180));
        secret = [[NSSecureTextField alloc] initWithFrame:NSMakeRect(10, 10, 660, 26)];
        [window.contentView addSubview:field];
        [window.contentView addSubview:secret];
        [window makeFirstResponder:field];
        [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown | NSEventMaskFlagsChanged |
                                                      NSEventMaskLeftMouseDown | NSEventMaskLeftMouseUp
                                              handler:^NSEvent *(NSEvent *e) {
            BOOL mouse = e.type == NSEventTypeLeftMouseDown || e.type == NSEventTypeLeftMouseUp;
            NSString *chars = mouse ? @"мышь" : e.type == NSEventTypeKeyDown ? e.characters : @"";
            [events addObject:@[ @(nowMs()), @(mouse ? e.type : e.keyCode), chars ?: @"", @(e.modifierFlags) ]];
            return e;
        }];
        run(@"front", @"");
        [NSThread detachNewThreadWithBlock:^{ obey(); }];
        [NSApp run];
    }
    return 0;
}
