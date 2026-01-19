import socket
import requests
from loguru import logger

def get_local_ip() -> str:
    """
    Get the physical local IP address using psutil, avoiding VPN/Virtual interfaces.
    
    This function enumerates all network interfaces and selects the most appropriate
    physical LAN IP address by:
    1. Filtering out loopback (127.x.x.x), link-local (169.254.x.x), and VPN (198.18.x.x) addresses
    2. Prioritizing addresses in order: 172.x.x.x (SZU Dorm) → 10.x.x.x → 192.168.x.x
    3. Falling back to socket method if no suitable interface found
    
    Returns:
        str: The local IP address.
    """
    candidates = []
    
    try:
        import psutil
        # Get all network interfaces
        interfaces = psutil.net_if_addrs()
        
        for iface_name, addrs in interfaces.items():
            for addr in addrs:
                # We only want IPv4
                if addr.family != socket.AF_INET:
                    continue
                
                ip = addr.address
                
                # Exclude Loopback
                if ip.startswith("127."):
                    continue
                # Exclude Link-Local (APIPA)
                if ip.startswith("169.254."):
                    continue
                # CRITICAL: Exclude Clash/VPN Reserved Range
                if ip.startswith("198.18."):
                    logger.debug(f"Ignored VPN IP: {ip} ({iface_name})")
                    continue
                
                # Categorize priorities
                if ip.startswith("172."):  # SZU Dorm Network - Priority 1
                    logger.info(f"Detected Priority 1 IP (SZU Dorm): {ip} ({iface_name})")
                    return ip  # Return immediately if found
                elif ip.startswith("10."):
                    candidates.append((2, ip, iface_name))
                elif ip.startswith("192.168."):
                    candidates.append((3, ip, iface_name))
                else:
                    # Any other valid IPv4
                    candidates.append((4, ip, iface_name))
        
        # If no Priority 1 found, sort valid candidates
        if candidates:
            # Sort by priority (ascending)
            candidates.sort(key=lambda x: x[0])
            priority, best_ip, iface_name = candidates[0]
            logger.info(f"Selected Priority {priority} IP: {best_ip} ({iface_name})")
            return best_ip
            
    except ImportError:
        logger.warning("psutil not installed, falling back to socket method")
    except Exception as e:
        logger.error(f"Failed to resolve IP via psutil: {e}")
    
    # Absolute Fallback (Standard Socket Method)
    logger.warning("Falling back to socket method...")
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            # Connect to an external server (doesn't actually send data)
            s.connect(("8.8.8.8", 80))
            fallback_ip = s.getsockname()[0]
            logger.debug(f"Socket fallback detected IP: {fallback_ip}")
            return fallback_ip
    except Exception as e:
        logger.error(f"Socket fallback failed: {e}")
        return "127.0.0.1"

def is_internet_connected(test_url: str = "http://connect.rom.miui.com/generate_204", timeout: int = 3) -> bool:
    """
    检查互联网连接状态 (Captive Portal Detection)
    :param test_url: 用于测试的网站 (默认使用 MIUI 的 204 检测接口)
    :param timeout: 超时时间 (秒)
    :return: True (通) / False (断/被劫持)
    """
    try:
        # allow_redirects=False: 禁止跟随重定向，防止被跳转到登录页
        resp = requests.head(test_url, timeout=timeout, allow_redirects=False)
        
        # 只有当状态码为 204 (MIUI) 或 200 (普通网站且无重定向) 时才认为网络正常
        if resp.status_code == 204:
            return True
        if resp.status_code == 200 and test_url != "http://connect.rom.miui.com/generate_204":
            return True
            
        logger.debug(f"Network check failed. Status: {resp.status_code}, URL: {test_url}")
        return False
    except Exception as e:
        logger.debug(f"Network check exception: {e}")
        return False
