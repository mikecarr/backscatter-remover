-- Backscatter.app: LightCraft hands it a photo (Edit In > Open Original in Other Editor); opened on its
-- own, it opens LightCraft so that it listens. make-app.sh fills in the port.
property thePort : "@PORT@"

on open thePhotos
	if (count of thePhotos) is not 1 then
		tell me to activate
		display dialog "Choose one photo at a time." with title "Backscatter" buttons {"OK"} default button 1 with icon caution
		return
	end if
	set theFile to POSIX path of (item 1 of thePhotos)
	set theTool to POSIX path of (path to resource "backscatter")
	set progress total steps to -1
	set progress description to "Removing backscatter…"
	set progress additional description to "This takes about 45 seconds. Leave the photo open in LightCraft."
	try
		set theResult to do shell script (quoted form of theTool) & " --port " & thePort & " --photo " & (quoted form of theFile)
	on error theProblem
		tell me to activate
		display dialog theProblem with title "Backscatter" buttons {"OK"} default button 1 with icon caution
		return
	end try
	display dialog theResult with title "Backscatter" buttons {"OK"} default button 1 giving up after 10
end open

on run
	try
		do shell script "/usr/bin/nc -z 127.0.0.1 " & thePort
		display dialog "LightCraft is ready. Open a photo, right-click it and choose Edit In > Open Original in Other Editor." with title "Backscatter" buttons {"OK"} default button 1
		return
	end try
	try
		do shell script "/usr/bin/pgrep -x LightCraft"
		display dialog "LightCraft is open, but not in a way that Backscatter can reach. Quit LightCraft, then open Backscatter again." with title "Backscatter" buttons {"OK"} default button 1 with icon caution
		return
	end try
	do shell script "/usr/bin/open -a LightCraft --args --control " & thePort
end run
