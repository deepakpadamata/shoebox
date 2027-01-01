#!/bin/bash
# Windows 11 VM on nest (HDD image, SSD host). Needs: reboot nest once for KVM.
# Usage: scripts/vm-windows.sh [boot]   (boot = install from ISO, default: run installed)
ssh h4wke@192.168.0.2 'qemu-system-x86_64 -machine q35,kvm=on -cpu host -m 8G -smp 4 \
  -drive file=/mnt/disk1/win11.qcow2,format=qcow2,if=virtio,cache=writeback \
  -drive file=/mnt/disk1/Win11.iso,media=cdrom,readonly=on,if=ide,index=2 \
  -netdev user,id=net0,hostfwd=tcp::3389-:3389 -device virtio-net-pci,netdev=net0 \
  -vga std -display spice -spice port=5930,addr=192.168.0.2 -daemonize'
