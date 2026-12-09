# File capabilities for the long-lived Native Zygote. Execution is restricted to root/system;
# the process independently validates its init parent and every system_server peer before it
# accepts a typed specialization request.

[system/bin/native_process_launcher64]
mode: 0750
user: AID_ROOT
group: AID_SYSTEM
caps: SETUID SETGID SETPCAP SYS_ADMIN WAKE_ALARM NET_ADMIN NET_RAW NET_BIND_SERVICE SYS_NICE NET_BROADCAST BLOCK_SUSPEND
