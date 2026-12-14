-- Server-owned proximity policy; distances live in the manifest.
local modes = {whisper = 0, normal = 1, shout = 2}
register_command("voicerange", function(src, args)
    if src == 0 then return end
    local label = string.lower(args[1] or "")
    local mode = modes[label]
    if mode == nil then
        notice(src, "Usage: /voicerange whisper | normal | shout")
        return
    end
    local metres = voice.set_mode(src, mode)
    if metres ~= nil then
        notice(src, string.format("Voice range: %s (%g m). Hold your talk key to speak.", label, metres))
    end
end, {help = "proximity voice distance: /voicerange whisper | normal | shout", usage = "/voicerange <whisper | normal | shout>",
    details = {"whisper, normal, shout: how far your voice carries"}, complete = {{"whisper", "normal", "shout"}}})
