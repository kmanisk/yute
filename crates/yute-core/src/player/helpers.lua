local mp = require 'mp'
local utils = require 'mp.utils'
local script_source = debug.getinfo(1, 'S').source
local directory = script_source:sub(1,1) == '@' and utils.split_path(script_source:sub(2)) or nil
local original_speed = nil
local copying = false

local function restore_speed()
    if original_speed then
        local speed = original_speed
        original_speed = nil
        mp.set_property_number("speed", speed)
    end
end

mp.add_forced_key_binding("Alt+RIGHT", "yute-hold-speed", function(event)
    if event.event == "down" and not original_speed then
        original_speed = mp.get_property_number("speed", 1)
        mp.set_property_number("speed", math.max(2, original_speed))
    elseif event.event == "up" then
        restore_speed()
    end
end, {complex=true})
mp.register_event("end-file", restore_speed)
mp.register_event("shutdown", restore_speed)
mp.observe_property("focused", "bool", function(_, focused)
    if focused == false then restore_speed() end
end)

mp.add_forced_key_binding("Ctrl+S", "yute-copy-frame", function()
    if copying then return end
    if not mp.get_property_native("video-params") then
        mp.osd_message("No video frame")
        return
    end
    if not directory then
        mp.osd_message("Screenshot directory unavailable")
        return
    end
    local path = utils.join_path(directory, "frame.png")
    local ok = pcall(mp.commandv, "screenshot-to-file", path, "video")
    local file = ok and io.open(path, "rb")
    if not file then
        os.remove(path)
        mp.osd_message("Screenshot unavailable")
        return
    end
    local size = file:seek("end")
    file:close()
    if not size or size > 32 * 1024 * 1024 then
        os.remove(path)
        mp.osd_message("Screenshot exceeds clipboard limit")
        return
    end
    local args
    if os.getenv("WAYLAND_DISPLAY") then
        -- Pass the private file path as a positional argument, not shell code.
        args = {"sh", "-c", 'exec wl-copy --type image/png < "$1"', "yute-copy", path}
    else
        args = {"xclip", "-selection", "clipboard", "-t", "image/png", "-i", path}
    end
    copying = true
    mp.command_native_async({name="subprocess",args=args,
        playback_only=false,capture_stdout=false,capture_stderr=true}, function(success,result)
        os.remove(path)
        copying = false
        if success and result and result.status == 0 then
            mp.osd_message("Frame copied")
        else
            mp.osd_message("Clipboard unavailable")
        end
    end)
end)
